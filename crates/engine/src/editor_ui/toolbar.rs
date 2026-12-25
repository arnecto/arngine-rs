//! The bar on top: level file, undo and redo, adding objects, and playing.

use egui::{Popup, ScrollArea, Sense, TextEdit, Ui, vec2};

use super::icons::Icon;
use super::settings;
use super::theme::{self, ROW_HEIGHT};
use super::widgets::IconButton;
use crate::editor::gizmo::Tool;
use crate::editor::{self, EditScene, Editor, Spawn};
use crate::editor_settings::Settings;
use crate::level;
use crate::level::files::LevelFiles;
use crate::log;
use crate::sun::Sun;
use crate::zone;

/// Width of the scene name field, in points.
const NAME_WIDTH: f32 = 150.0;
/// Width of the entries of the menus, in points.
const MENU_WIDTH: f32 = 190.0;
/// Height of the window that the list of scenes leaves to the rest, in points.
const LIST_MARGIN: f32 = 150.0;

pub(super) fn show<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    sun: &mut Sun,
    files: &mut LevelFiles<S>,
    spawn: Spawn,
    (settings, menus): (&mut Settings, &mut ProgramMenus),
) {
    ui.horizontal_wrapped(|ui| {
        file_controls(ui, editor, scene, sun, files, false);
        ui.separator();
        history(ui, editor, scene, sun);
        ui.separator();
        tools(ui, editor, &mut settings.snap);
        ui.separator();
        add_menu(ui, editor, scene, spawn);
        program_menus(ui, menus);
        ui.separator();
        play(ui, editor, scene);
        ui.separator();
        let gear = ui.add(IconButton::new(Icon::Gear, "Settings"));
        settings::menu(&gear, settings);
    });
}

/// The gizmo tools and the snap switch.
pub(super) fn tools<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, snap: &mut bool) {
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
pub(super) fn history<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    sun: &mut Sun,
) {
    let undo = ui.add_enabled(editor.can_undo(), IconButton::new(Icon::Undo, ""));
    if undo.on_hover_text("Undo (Ctrl+Z)").clicked() {
        editor.undo(scene, sun);
    }
    let redo = ui.add_enabled(editor.can_redo(), IconButton::new(Icon::Redo, ""));
    let redo = redo.on_hover_text("Redo (Ctrl+Y or Ctrl+Shift+Z)");
    if redo.clicked() {
        editor.redo(scene, sun);
    }
}

/// Play and Restore layout.
pub(super) fn play<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S) {
    let theme = theme::of(ui.ctx());
    let play = IconButton::new(Icon::Play, "Play (Enter)").fill(theme.play);
    if ui
        .add(play)
        .on_hover_text("While playing, press E to return to the editor.")
        .clicked()
    {
        editor.start(scene);
        log::info("editor", format_args!("{}", editor.status(scene)));
    }
    let restore = ui.add(IconButton::new(Icon::Reset, ""));
    if restore.on_hover_text("Restore layout (R)").clicked() {
        editor.reset(scene);
    }
}

/// Name field, unsaved mark, the Open menu and Save.
pub(super) fn file_controls<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    sun: &mut Sun,
    files: &mut LevelFiles<S>,
    // In a narrow card: a short name field, and icons without words.
    compact: bool,
) {
    let folder = files.folder_name().to_owned();
    let name = TextEdit::singleline(&mut files.name)
        .char_limit(level::MAX_NAME_LEN)
        .hint_text("Scene name")
        .desired_width(if compact { 130.0 } else { NAME_WIDTH });
    ui.add(name).on_hover_ui(|ui| {
        ui.label(format!("Scene name, stored as {folder}/<name>.json"));
    });
    // The room is kept without the dot too, so that nothing moves.
    let (rect, response) = ui.allocate_exact_size(vec2(8.0, ROW_HEIGHT), Sense::hover());
    if files.unsaved(scene, *sun) {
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
    Popup::menu(&open).show(|ui| open_menu(ui, editor, scene, sun, files));
    let save = ui.add(IconButton::new(
        Icon::Save,
        if compact { "" } else { "Save" },
    ));
    if save.on_hover_text("Save (Ctrl+S)").clicked() {
        files.save(scene, *sun);
    }
}

/// The saved scenes, a click loads one, and the default scene.
fn open_menu<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    sun: &mut Sun,
    files: &mut LevelFiles<S>,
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
        editor.restore_default(scene);
    }
    if let Some(name) = chosen {
        files.load(&name, scene, editor, sun);
    }
}

/// The menus that the program added to the toolbar, and the entry chosen in one of them.
#[derive(Debug, Default)]
pub(super) struct ProgramMenus {
    /// The title of each and its entries.
    pub(super) list: Vec<(String, Vec<String>)>,
    /// Which menu and which of its entries, until the program takes it.
    pub(super) chosen: Option<(usize, usize)>,
}

/// Those menus, each after a separator; nothing if there are none.
pub(super) fn program_menus(ui: &mut Ui, menus: &mut ProgramMenus) {
    for (menu, (title, entries)) in menus.list.iter().enumerate() {
        ui.separator();
        let button = ui.add(IconButton::new(Icon::ChevronDown, title).boxed());
        Popup::menu(&button).show(|ui| {
            for (entry, label) in entries.iter().enumerate() {
                let item = IconButton::new(Icon::Blank, label)
                    .align_left()
                    .min_width(MENU_WIDTH);
                if ui.add(item).clicked() {
                    menus.chosen = Some((menu, entry));
                }
            }
        });
    }
}

/// What the scene's module says can be added; an entry is disabled when its group is full.
pub(super) fn add_menu<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    spawn: Spawn,
) {
    let add = ui.add(IconButton::new(Icon::Plus, "Add").boxed());
    Popup::menu(&add).show(|ui| {
        let catalog = scene.catalog();
        let mut above = None;
        for (index, addition) in catalog.additions.iter().enumerate() {
            let Some(index_of_group) = catalog.group_of(addition) else {
                continue;
            };
            let Some(group) = catalog.groups.get(index_of_group) else {
                continue;
            };
            if above.is_some_and(|above| above != index_of_group) {
                ui.separator();
            }
            above = Some(index_of_group);
            let entry = IconButton::new(Icon::Marks(group.icon), addition.label)
                .align_left()
                .min_width(MENU_WIDTH);
            let room = editor::can_add(scene, index);
            let response = ui.add_enabled(room, entry).on_disabled_hover_ui(|ui| {
                ui.label(format!("Limit of {} {} reached.", group.most, group.many));
            });
            if response.clicked() {
                editor.add(scene, index, spawn);
            }
        }
        // Zones are the engine's, in every scene.
        if above.is_some() {
            ui.separator();
        }
        let entry = IconButton::new(Icon::Marks(zone::GROUP.icon), "Zone")
            .align_left()
            .min_width(MENU_WIDTH);
        let room = scene.world().passive.zones.len() < zone::MAX_ZONES;
        let response = ui.add_enabled(room, entry).on_disabled_hover_ui(|ui| {
            ui.label(format!("Limit of {} zones reached.", zone::MAX_ZONES));
        });
        if response.clicked() {
            editor.add_zone(scene, spawn);
        }
    });
}
