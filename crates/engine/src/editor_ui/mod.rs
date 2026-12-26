//! The panels of the editor (spec section 3.12): a toolbar, the object list, the
//! inspector and a status bar, for any `EditScene`. What they list and which fields they show
//! follows from the scene's `object::Catalog`. They only read and call `Editor`, the scene,
//! `Sun` and `LevelFiles`; the rules (limits, what moves, file checks) stay in those.

mod browser;
mod console;
mod floating;
mod gizmo;
mod icons;
mod inspector;
mod menu;
mod outliner;
mod play;
mod preview;
mod settings;
mod status;
mod theme;
mod thumbnails;
mod toolbar;
mod tree;
mod widgets;
mod zones;

use std::path::PathBuf;
use std::sync::Mutex;

use egui::{
    Align2, Area, CursorIcon, Event, Frame, Key, Margin, Order, Panel, PointerButton, Pos2, Rect,
    ScrollArea, Ui, vec2,
};

use crate::asset_index::{AssetIndex, Roots};
use crate::assets::Folders;
use crate::editor::gizmo::{Camera, GizmoView, Tool};
use crate::editor::{EditScene, Editor, Spawn};
use crate::editor_settings::{self, PanelLayout, Settings, ThemeName};
use crate::level::files::LevelFiles;
#[cfg(test)]
use crate::level::message::Message;
use crate::log::{self, Log};
use crate::sun::Sun;
use browser::{Asked, Browser};
use console::Console;
use icons::Icon;
pub(crate) use play::stop_chip;
use widgets::IconButton;

/// Narrowest and widest the side panels can be made, in points.
const SIDE_WIDTHS: std::ops::RangeInclusive<f32> = 200.0..=360.0;
const OUTLINER_WIDTH: f32 = 220.0;
const INSPECTOR_WIDTH: f32 = 310.0;
/// Height of the console or the asset browser under the 3D view, and what it can be made.
const BOTTOM_HEIGHT: f32 = 160.0;
const BOTTOM_HEIGHTS: std::ops::RangeInclusive<f32> = 90.0..=400.0;

/// What the panel under the 3D view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Console,
    Assets,
}

impl Tab {
    /// Shows `tab`, or closes the panel if it shows already.
    fn toggle(open: &mut Option<Tab>, tab: Tab) {
        *open = (*open != Some(tab)).then_some(tab);
    }
}

pub use crate::level::message::DataReport;

/// What the panels need to know about the frame they are drawn in.
#[derive(Clone, Copy, Debug)]
pub struct FrameContext {
    pub spawn: Spawn,
    /// Length of the last frame, for the frame rate.
    pub seconds: f32,
    /// The camera of the picture, for the gizmo.
    pub camera: Camera,
}

/// What the panels ask of the window, which holds the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Actions {
    /// Centre the camera, as the C key does.
    pub focus: bool,
}

/// Gives egui's widgets the default look of the editor. Once, when the context is made.
pub fn install_theme(context: &egui::Context) {
    theme::install(context, ThemeName::default());
}

/// What the panels show and change.
pub struct Model<'a, S: EditScene> {
    pub editor: &'a mut Editor<S>,
    pub scene: &'a mut S,
    pub sun: &'a mut Sun,
    pub files: &'a mut LevelFiles<S>,
    pub data: DataReport<'a>,
}

/// What the editor's UI keeps between frames.
#[derive(Debug)]
pub struct EditorUi {
    settings: Settings,
    /// The settings as they are in the file (or would be, without one).
    stored: Settings,
    file: Option<PathBuf>,
    /// H: no panels, only the way back.
    hidden: bool,
    console: Console,
    browser: Browser,
    /// The panel under the 3D view, if one is open.
    bottom: Option<Tab>,
    /// What the console shows.
    log: &'static Mutex<Log>,
    /// The newest line logged when a frame of edit mode began; `None` while playing.
    edited_at: Option<u64>,
    /// The model that the next click on the ground places, by its path below `assets`.
    placing: Option<String>,
    /// The model that is dragged from the asset browser, by its path below `assets`.
    dragging: Option<String>,
    /// A model that was let go over the view, and the pixel of the window it was let go at.
    dropped: Option<(String, (f64, f64))>,
    /// A map that was asked for, by its path below `assets`.
    map: Option<String>,
    /// The menu of a right click in the 3D view, while it is open.
    view_menu: Option<menu::ViewMenu>,
    /// Whether a popup (a menu or a colour picker) was open in the last frame.
    popup_open: bool,
    /// The program's own menus in the toolbar.
    menus: toolbar::ProgramMenus,
}

impl EditorUi {
    /// With the settings of `file`; `None` remembers nothing. A broken file logs one
    /// error line and the defaults are used.
    pub fn open(file: Option<PathBuf>) -> Self {
        let loaded = file.as_deref().map(editor_settings::load);
        let settings = match loaded {
            Some(Ok(settings)) => settings,
            Some(Err(error)) => {
                log::error(
                    "editor",
                    format_args!("cannot read the editor settings, using the defaults: {error}"),
                );
                Settings::default()
            }
            None => Settings::default(),
        };
        Self {
            settings,
            stored: settings,
            file,
            hidden: false,
            console: Console::default(),
            browser: Browser::default(),
            bottom: None,
            log: &log::LOG,
            edited_at: None,
            placing: None,
            dragging: None,
            dropped: None,
            map: None,
            view_menu: None,
            popup_open: false,
            menus: toolbar::ProgramMenus::default(),
        }
    }

    /// With an asset browser for the files of `folders`. They are first read when it is
    /// opened.
    pub fn browsing(mut self, folders: &Folders) -> Self {
        self.browser = Browser::new(AssetIndex::new(Roots::of(folders)));
        self
    }

    /// Adds a menu of the program's own to the toolbar.
    pub(crate) fn add_program_menu(&mut self, title: &str, entries: &[&str]) {
        let entries = entries.iter().map(|&entry| entry.to_string()).collect();
        self.menus.list.push((title.to_string(), entries));
    }

    /// The entry chosen in one of them, once: which menu, in the order they were added, and
    /// which entry.
    pub(crate) fn take_chosen(&mut self) -> Option<(usize, usize)> {
        self.menus.chosen.take()
    }

    /// The model that waits for a click on the ground.
    pub(crate) fn placing(&self) -> Option<&str> {
        self.placing.as_deref()
    }

    /// Ends the wait for a click and a drag of a model; whether there was one.
    pub(crate) fn stop_placing(&mut self) -> bool {
        let dragged = self.dragging.take().is_some();
        self.placing.take().is_some() || dragged
    }

    /// As if the model at `path` had been let go at `pixel`.
    #[cfg(test)]
    pub(crate) fn drop_at(&mut self, path: &str, pixel: (f64, f64)) {
        self.dropped = Some((path.to_string(), pixel));
    }

    /// The model that was let go over the view, once, and the pixel it was let go at.
    pub(crate) fn take_dropped(&mut self) -> Option<(String, (f64, f64))> {
        self.dropped.take()
    }

    /// The map that is to be imported, once, by its path below `assets`.
    pub(crate) fn take_map(&mut self) -> Option<String> {
        self.map.take()
    }

    /// Opens the menu of the selection at a pixel of the window.
    pub(crate) fn open_view_menu(&mut self, pixel: (f64, f64)) {
        self.view_menu = Some(menu::ViewMenu::at(pixel));
    }

    /// Closes that menu; whether it was open.
    pub(crate) fn close_view_menu(&mut self) -> bool {
        self.view_menu.take().is_some()
    }

    /// Whether a popup is open, which an Esc closes (egui does so itself).
    pub(crate) fn popup_open(&self) -> bool {
        self.popup_open
    }

    /// Changes when the files that the asset browser lists do, once it has been opened.
    pub(crate) fn asset_revision(&self) -> u64 {
        self.browser.index.revision()
    }

    /// Draws the panels of one frame; while the scene is played, only the way back to the
    /// editor.
    pub fn show<S: EditScene>(
        &mut self,
        root: &mut Ui,
        model: Model<'_, S>,
        frame: FrameContext,
    ) -> Actions {
        let mut actions = Actions::default();
        self.popup_open = false;
        if theme::installed(root.ctx()) != self.settings.theme {
            theme::install(root.ctx(), self.settings.theme);
            root.set_style(root.ctx().global_style());
        }
        self.browser.update();
        if model.editor.active() {
            self.edited_at = Some(log::lock(self.log).newest());
        } else {
            self.play_begins();
            // H hides this too: E still goes back.
            if !self.hidden {
                play::show(root, model.editor, model.scene.catalog());
            }
            return actions;
        }
        if key_pressed(root, Key::H) {
            self.hidden = !self.hidden;
        }
        if !self.hidden {
            if key_pressed(root, Key::Backtick) {
                Tab::toggle(&mut self.bottom, Tab::Console);
            }
            if key_pressed(root, Key::B) {
                Tab::toggle(&mut self.bottom, Tab::Assets);
            }
            for (key, tool) in [
                (Key::Num1, Tool::Select),
                (Key::Num2, Tool::Move),
                (Key::Num3, Tool::Rotate),
            ] {
                if key_pressed(root, key) {
                    model.editor.tool = tool;
                }
            }
        }
        let Model {
            editor,
            scene,
            sun,
            files,
            data,
        } = model;
        let model = Model {
            editor: &mut *editor,
            scene: &mut *scene,
            sun,
            files,
            data,
        };
        // The panels borrow the editor for a shorter time: it is needed below.
        if self.hidden {
            self.hidden = !show_chip(root);
        } else {
            match self.settings.layout {
                PanelLayout::Docked => self.docked(root, model, frame, &mut actions),
                PanelLayout::Float => {
                    floating::show(root.ctx(), self, model, frame.spawn, &mut actions);
                }
            }
        }
        // A sound whose stop button is out of sight is stopped.
        if self.hidden || self.bottom != Some(Tab::Assets) {
            self.browser.preview.stop();
        }
        editor.set_gizmo_view(GizmoView {
            shown: !self.hidden,
            snap: self.settings.snap,
            scale: root.ctx().pixels_per_point(),
        });
        // Never while the scene runs.
        if !self.hidden && editor.active() {
            zones::draw(root, editor, scene, &frame.camera);
        }
        gizmo::draw(root, editor, scene, &frame.camera);
        if self.hidden {
            self.dragging = None;
        }
        // What the panels along the edges leave of the window.
        let view = root.available_rect_before_wrap();
        self.drag_model(root, view, &frame.camera);
        if let Some(path) = &self.placing {
            placing_hint(root, path);
        }
        if let Some(menu) = &mut self.view_menu
            && !menu.show(root, editor, scene, frame.spawn.at)
        {
            self.view_menu = None;
        }
        // A field being dragged is one undo step; a new press starts the next one.
        if root.input(|i| !i.pointer.any_down() || i.pointer.any_pressed()) {
            editor.commit();
        }
        self.popup_open = egui::Popup::is_any_open(root.ctx());
        self.remember();
        actions
    }

    /// Panels along the edges of the window.
    fn docked<S: EditScene>(
        &mut self,
        root: &mut Ui,
        model: Model<'_, S>,
        frame: FrameContext,
        actions: &mut Actions,
    ) {
        let Model {
            editor,
            scene,
            sun,
            files,
            data,
        } = model;
        let fill = theme::of(root.ctx()).panel;
        let bar = Frame::NONE.fill(fill).inner_margin(Margin::symmetric(8, 5));
        let side = Frame::NONE.fill(fill);
        Panel::top("editor toolbar").frame(bar).show(root, |ui| {
            toolbar::show(
                ui,
                editor,
                scene,
                sun,
                files,
                frame.spawn,
                (&mut self.settings, &mut self.menus),
            );
        });
        Panel::bottom("editor status").frame(bar).show(root, |ui| {
            let console = (&mut self.console, self.log, &mut self.bottom);
            status::show(ui, editor, scene, files, data, frame.seconds, console);
        });
        if self.bottom.is_some() {
            Panel::bottom("editor bottom")
                .resizable(true)
                .default_size(BOTTOM_HEIGHT)
                .size_range(BOTTOM_HEIGHTS)
                .frame(bar)
                .show(root, |ui| {
                    self.bottom_panel(ui, editor, scene, sun, files);
                });
        }
        Panel::left("editor outliner")
            .resizable(true)
            .default_size(OUTLINER_WIDTH)
            .size_range(SIDE_WIDTHS)
            .frame(side)
            .show(root, |ui| {
                panel_title(ui, "Outliner");
                outliner::show(ui, editor, scene, true, frame.spawn.at);
            });
        Panel::right("editor inspector")
            .resizable(true)
            .default_size(INSPECTOR_WIDTH)
            .size_range(SIDE_WIDTHS)
            .frame(side)
            .show(root, |ui| {
                panel_title(ui, "Inspector");
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    inspector::show(ui, editor, scene, sun, data, actions);
                });
            });
    }

    /// The console or the asset browser, whichever is open. A scene chosen in the browser
    /// is opened as from the Open menu.
    fn bottom_panel<S: EditScene>(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor<S>,
        scene: &mut S,
        sun: &mut Sun,
        files: &mut LevelFiles<S>,
    ) {
        match self.bottom {
            Some(Tab::Console) => {
                let clear_on_play = &mut self.settings.clear_on_play;
                self.console.show(ui, self.log, clear_on_play);
            }
            Some(Tab::Assets) => match self.browser.show(ui) {
                Some(Asked::Open(name)) => files.load(&name, scene, editor, sun),
                Some(Asked::Place(path)) => self.placing = Some(path),
                Some(Asked::Map(path)) => {
                    self.placing = None;
                    self.map = Some(path);
                }
                Some(Asked::Drag(path)) => {
                    self.placing = None;
                    self.dragging = Some(path);
                }
                None => {}
            },
            None => {}
        }
    }

    /// Follows a model that is dragged from the asset browser: says at the pointer what
    /// letting go would do, and remembers where it was let go over the `view`. Letting go
    /// over a panel, above the horizon or Esc ends the drag without placing.
    fn drag_model(&mut self, ui: &Ui, view: Rect, camera: &Camera) {
        if self.dragging.is_none() {
            return;
        }
        if key_pressed(ui, Key::Escape) {
            self.dragging = None;
            return;
        }
        let (pointer, released, held) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.button_released(PointerButton::Primary),
                input.pointer.button_down(PointerButton::Primary) && input.focused,
            )
        });
        let scale = f64::from(ui.ctx().pixels_per_point());
        // Over the view: not over a panel, a card or a menu.
        let pixel = pointer
            .filter(|&at| {
                view.contains(at)
                    && ui
                        .ctx()
                        .layer_id_at(at)
                        .is_none_or(|layer| layer.order == Order::Background)
            })
            .map(|at| (f64::from(at.x) * scale, f64::from(at.y) * scale));
        let ground = pixel.filter(|&pixel| camera.ray(pixel).ground().is_some());
        if released {
            let path = self.dragging.take();
            self.dropped = path.zip(ground);
        } else if !held {
            // The release never came.
            self.dragging = None;
        } else if let (Some(at), Some(path)) = (pointer, &self.dragging) {
            let what = match (pixel, ground) {
                (_, Some(_)) => "Release to place",
                (Some(_), None) => "No ground here for",
                (None, _) => "Drag to the ground to place",
            };
            let picture = self.browser.thumbnails.ready(path);
            drag_hint(ui, at, what, path, picture);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    /// Ends what belongs to edit mode only. The program calls it for a game of its own, which
    /// these panels do not see.
    pub(crate) fn play_begins(&mut self) {
        if let Some(mark) = self.edited_at.take()
            && self.settings.clear_on_play
        {
            // What the start of play itself logged stays.
            log::lock(self.log).remove_through(mark);
        }
        self.stop_placing();
        self.view_menu = None;
        self.browser.preview.stop();
    }

    /// Writes the settings file when a setting changed.
    fn remember(&mut self) {
        if self.settings == self.stored {
            return;
        }
        self.stored = self.settings;
        if let Some(file) = &self.file
            && let Err(error) = editor_settings::save(file, self.settings)
        {
            log::error(
                "editor",
                format_args!("cannot save the editor settings: {error}"),
            );
        }
    }
}

/// Says at the top of the view what the next click does. It takes no input, so the click
/// reaches the ground behind it.
fn placing_hint(ui: &Ui, path: &str) {
    Area::new(egui::Id::unique("editor placing hint"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 52.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                let name = path.rsplit('/').next().unwrap_or(path);
                let text = format!("Click the ground to place {name} (Esc cancels)");
                ui.add(egui::Label::new(text).extend());
            });
        });
}

/// Goes with the pointer while a model is dragged. It takes no input.
fn drag_hint(ui: &Ui, at: Pos2, what: &str, path: &str, picture: Option<&egui::TextureHandle>) {
    Area::new(egui::Id::unique("editor drag hint"))
        .order(Order::Tooltip)
        .fixed_pos(at + vec2(16.0, 12.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    if let Some(picture) = picture {
                        ui.image((picture.id(), vec2(32.0, 32.0)));
                    }
                    ui.add(egui::Label::new(what).extend());
                    ui.add(egui::Label::new(name).extend());
                });
            });
        });
}

/// Whether `wanted` was pressed, by its place on the keyboard. Not while a text field has
/// the keys.
fn key_pressed(ui: &Ui, wanted: Key) -> bool {
    // A frame laid out twice sees its keys twice.
    if ui.ctx().current_pass_index() != 0 || ui.ctx().text_edit_focused() {
        return false;
    }
    ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                } if physical_key.unwrap_or(*key) == wanted && modifiers.is_none()
            )
        })
    })
}

/// The way back to a hidden UI. Returns whether it was taken.
fn show_chip(ui: &Ui) -> bool {
    let mut clicked = false;
    Area::new(egui::Id::unique("editor show chip"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-12.0, -12.0))
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                clicked = ui.add(IconButton::new(Icon::Hide, "Show UI (H)")).clicked();
            });
        });
    clicked
}

/// The strip with the name of a side panel.
fn panel_title(ui: &mut Ui, title: &str) {
    let theme = theme::of(ui.ctx());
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
    use glam::{Quat, Vec3};

    use super::*;
    use crate::asset_index::tests::Temp;
    use crate::audio::Audio;
    use crate::base::Pose;
    use crate::editor;
    use crate::editor::toy::{ADD_BLOCK, ADD_LARGE, BLOCK, MOST_BLOCKS, POST, ROBOT, Toy};
    use crate::object::Value;
    use crate::world::ObjectId;
    use crate::zone::{Zone, ZoneShape};

    const SPAWN: Spawn = Spawn {
        at: Vec3::ZERO,
        facing: Vec3::X,
    };

    const REPORT: DataReport = DataReport {
        title: "Data",
        lines: &[
            Message {
                text: String::new(),
                error: false,
            },
            Message {
                text: String::new(),
                error: true,
            },
        ],
    };

    fn a_zone() -> Zone {
        Zone {
            name: "finish".to_string(),
            pose: Pose {
                position: Vec3::new(5.0, 1.0, 5.0),
                rotation: Quat::IDENTITY,
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::ONE,
            },
        }
    }

    /// Looking at the middle of the default scene from above.
    fn test_camera() -> Camera {
        Camera {
            eye: Vec3::new(40.0, 12.0, 14.0),
            target: Vec3::new(50.0, 0.0, 0.0),
            fov_y: 1.0,
            size: (1280.0, 720.0),
        }
    }

    #[test]
    fn showing_the_panels_without_input_changes_nothing() {
        let themes = [ThemeName::Graphite, ThemeName::Slate, ThemeName::Light];
        let sizes = [(853.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)];
        let layouts = [PanelLayout::Docked, PanelLayout::Float];
        let cases = layouts.into_iter().flat_map(|layout| {
            themes.into_iter().flat_map(move |theme| {
                sizes.map(move |size| {
                    (
                        Settings {
                            layout,
                            theme,
                            ..Settings::default()
                        },
                        size,
                    )
                })
            })
        });
        let temp = Temp::new("quiet");
        temp.write("assets/sounds/beep.wav", b"x");
        temp.write("assets/models/broken.glb", b"x");
        temp.write("scenes/yard.json", b"{}");
        let bottoms = [None, Some(Tab::Console), Some(Tab::Assets)];
        for ((settings, size), tab) in cases.flat_map(|case| bottoms.map(|tab| (case, tab))) {
            let context = egui::Context::default();
            install_theme(&context);
            let mut panels = EditorUi::open(None);
            panels.settings = settings;
            panels.bottom = tab;
            panels.browser = Browser::new(AssetIndex::scanned(temp.roots()));
            panels.log = own_log();
            log::lock(panels.log).push(log::Level::Error, "scene", "broken".to_string());
            let mut scene = Toy::default();
            let mut editor = Editor::default();
            editor.toggle();
            let mut sun = Sun::default();
            let mut files = LevelFiles::new(None, None, &scene, sun);
            let added = scene.add(ADD_LARGE, SPAWN).expect("room for one");
            scene.world.load_passive(&[a_zone()], Default::default());
            let objects = scene.objects().chain(editor::zones(&scene));
            let objects: Vec<ObjectId> = objects.map(|object| object.id).collect();
            assert_eq!(objects.len(), 5);
            // Also with nothing selected, which shows the sun.
            for object in objects.into_iter().map(Some).chain([None]) {
                // Values with more decimals than are shown, and outside the fields' ranges.
                let mut pose = scene.object(ROBOT).expect("a robot").pose;
                pose.position = Vec3::new(10.123_456, 25.0, -0.000_123);
                pose.rotation = Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9);
                scene.place(added, pose);
                pose.position = Vec3::new(-3.000_111, 9.0, 4.0);
                scene.place(BLOCK, pose);
                editor.select(object);
                let (layout, passive) = (scene.layout.clone(), scene.world.passive.clone());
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
                                spawn: SPAWN,
                                seconds: 1.0 / 60.0,
                                camera: test_camera(),
                            };
                            let model = Model {
                                editor: &mut editor,
                                scene: &mut scene,
                                sun: &mut sun,
                                files: &mut files,
                                data: REPORT,
                            };
                            let actions = panels.show(ui, model, frame);
                            assert_eq!(actions, Actions::default());
                            let view = ui.available_rect_before_wrap();
                            if settings.layout == PanelLayout::Docked {
                                let sides = OUTLINER_WIDTH + INSPECTOR_WIDTH;
                                assert!(view.width() >= size.0 - sides - 8.0, "{view:?}");
                                let least = if tab.is_some() { 0.2 } else { 0.5 };
                                assert!(view.height() >= size.1 * least, "{view:?}");
                            } else {
                                // The cards float: the 3D view is the whole window.
                                assert_eq!(view.size(), egui::vec2(size.0, size.1));
                            }
                        })
                        .drop_without_applying_deltas();
                }
                let shown = format!("{object:?} at {size:?}, {tab:?}, {settings:?}");
                assert_eq!(log::lock(panels.log).entries().len(), 1, "{shown}");
                assert_eq!(scene.layout, layout, "{shown}");
                assert_eq!(scene.world.passive, passive, "{shown}");
                assert_eq!(sun, Sun::default());
                assert_eq!(files.message(), None);
            }
        }
    }

    #[test]
    fn the_three_numbers_share_a_row_at_the_default_width() {
        let context = egui::Context::default();
        install_theme(&context);
        let mut panels = EditorUi::open(None);
        let mut scene = Toy::default();
        let mut editor = Editor::default();
        editor.toggle();
        editor.select(Some(ROBOT));
        let mut sun = Sun::default();
        let mut files = LevelFiles::new(None, None, &scene, sun);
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
                    spawn: SPAWN,
                    seconds: 1.0 / 60.0,
                    camera: test_camera(),
                };
                let model = Model {
                    editor: &mut editor,
                    scene: &mut scene,
                    sun: &mut sun,
                    files: &mut files,
                    data: REPORT,
                };
                let _ = panels.show(ui, model, frame);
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

    /// An empty log that no other test writes to.
    fn own_log() -> &'static Mutex<Log> {
        Box::leak(Box::new(Mutex::new(Log::new(1000))))
    }

    /// The editor's UI alone, fed with input events.
    struct Harness {
        context: egui::Context,
        panels: EditorUi,
        scene: Toy,
        editor: Editor<Toy>,
        sun: Sun,
        files: LevelFiles<Toy>,
        size: egui::Vec2,
        /// Held during the following frames.
        modifiers: egui::Modifiers,
    }

    impl Harness {
        fn new() -> Self {
            let context = egui::Context::default();
            install_theme(&context);
            let scene = Toy::default();
            let mut editor = Editor::default();
            editor.toggle();
            let sun = Sun::default();
            let files = LevelFiles::new(None, None, &scene, sun);
            let mut harness = Self {
                context,
                panels: EditorUi::open(None),
                scene,
                editor,
                sun,
                files,
                size: egui::vec2(1280.0, 720.0),
                modifiers: egui::Modifiers::NONE,
            };
            // A log of its own: tests run side by side.
            harness.panels.log = own_log();
            // The first passes only measure the panels.
            for _ in 0..3 {
                harness.frame(Vec::new());
            }
            harness
        }

        /// In the floating layout, in a window of `size` points.
        fn floating(size: (f32, f32)) -> Self {
            let mut harness = Self::new();
            harness.panels.settings.layout = PanelLayout::Float;
            harness.size = egui::vec2(size.0, size.1);
            harness.settle();
            harness
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(Vec::new());
            }
        }

        fn card(&self, name: &'static str) -> egui::Rect {
            let id = floating::card_id(name);
            let rect = self.context.memory(|memory| memory.area_rect(id));
            rect.unwrap_or_else(|| panic!("no card {name}"))
        }

        /// Whether egui keeps a pointer at `at` for itself.
        fn takes(&mut self, at: egui::Pos2) -> bool {
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(Vec::new());
            self.context.egui_wants_pointer_input()
        }

        /// One frame with `events`; returns the texts drawn and their places.
        fn frame(&mut self, events: Vec<Event>) -> Vec<(String, egui::Pos2)> {
            self.shapes(events)
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => {
                        let centre = text.galley.rect.center().to_vec2();
                        Some((text.galley.text().to_owned(), text.pos + centre))
                    }
                    _ => None,
                })
                .collect()
        }

        /// One frame with `events`; returns what was drawn.
        fn shapes(&mut self, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            };
            let mut output = self.context.run_ui(input, |ui| {
                let frame = FrameContext {
                    spawn: SPAWN,
                    seconds: 1.0 / 60.0,
                    camera: test_camera(),
                };
                let model = Model {
                    editor: &mut self.editor,
                    scene: &mut self.scene,
                    sun: &mut self.sun,
                    files: &mut self.files,
                    data: REPORT,
                };
                let _ = self.panels.show(ui, model, frame);
            });
            output.textures_delta.clear();
            std::mem::take(&mut output.shapes)
        }

        fn place_of(&mut self, label: &str) -> egui::Pos2 {
            let texts = self.frame(Vec::new());
            let found = texts.iter().find(|(text, _)| text == label);
            found.unwrap_or_else(|| panic!("{label} in {texts:?}")).1
        }

        fn hold(&mut self, modifiers: egui::Modifiers) {
            self.modifiers = modifiers;
            self.frame(vec![Event::ModifiersChanged(modifiers)]);
        }

        fn click(&mut self, at: egui::Pos2) {
            let modifiers = self.modifiers;
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(Vec::new());
        }

        fn press_h(&mut self) {
            self.press(Key::H);
        }

        fn press(&mut self, code: Key) {
            let key = |pressed| Event::Key {
                key: code,
                physical_key: Some(code),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![key(true)]);
            self.frame(vec![key(false)]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn the_environment_panel_changes_the_level_in_undoable_steps() {
        let mut harness = Harness::new();
        harness.size = egui::vec2(1280.0, 1000.0);
        harness.settle();
        for label in [
            "Environment",
            "Light",
            "Sky",
            "Ambient",
            "Fog",
            "Zenith",
            "End",
        ] {
            harness.place_of(label);
        }
        assert!(!harness.files.unsaved(&harness.scene, harness.sun));
        let at = harness.place_of("Fog on");
        harness.click(at);
        assert!(harness.sun.environment.fog.on);
        assert!(harness.files.unsaved(&harness.scene, harness.sun));
        let at = harness.place_of("Reset to defaults");
        harness.click(at);
        assert_eq!(harness.sun, Sun::default());
        harness.editor.undo(&mut harness.scene, &mut harness.sun);
        assert!(harness.sun.environment.fog.on);
        harness.editor.undo(&mut harness.scene, &mut harness.sun);
        assert_eq!(harness.sun, Sun::default());
        assert!(!harness.editor.can_undo());
    }

    impl Harness {
        /// The row of the object list called `label`: the leftmost text that says so.
        fn row_of(&mut self, label: &str) -> egui::Pos2 {
            let texts = self.frame(Vec::new());
            let found = texts.iter().filter(|(text, _)| text == label);
            let leftmost = found.min_by(|a, b| a.1.x.total_cmp(&b.1.x));
            leftmost.unwrap_or_else(|| panic!("{label} in {texts:?}")).1
        }

        fn drag_row(&mut self, from: &str, to: egui::Pos2) {
            let at = self.row_of(from);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(at, true)]);
            self.frame(vec![Event::PointerMoved(at + egui::vec2(30.0, 3.0))]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)]);
            self.frame(Vec::new());
        }

        fn shows(&mut self, label: &str) -> bool {
            let texts = self.frame(Vec::new());
            texts.iter().any(|(text, _)| text == label)
        }

        fn parent(&self, child: ObjectId) -> Option<ObjectId> {
            self.scene.world.passive.parents.get(child)
        }
    }

    #[test]
    fn rows_are_dragged_under_each_other_and_out_again() {
        let mut harness = Harness::new();
        let layout = harness.scene.layout.clone();
        let block = harness.row_of("block 1");
        harness.drag_row("post 1", block);
        assert_eq!(harness.parent(POST), Some(BLOCK));
        assert_eq!(harness.scene.layout, layout);
        // Under the block, and set in.
        let (block, post) = (harness.row_of("block 1"), harness.row_of("post 1"));
        assert!(post.y > block.y && post.x > block.x, "{block:?} {post:?}");
        // Not under its own child.
        harness.drag_row("block 1", post);
        assert_eq!(harness.parent(BLOCK), None);

        // Folded, then found by a search.
        // The triangle is at the left edge of the docked list.
        let panel_left = 0.0;
        harness.click(egui::pos2(panel_left + 10.0, block.y));
        assert!(!harness.shows("post 1"), "folded");
        let search = harness.place_of("Search objects");
        harness.click(search);
        harness.frame(vec![Event::Text("post".to_string())]);
        assert!(harness.shows("post 1") && harness.shows("block 1"));
        assert!(!harness.shows("small robot 1"));
        for _ in 0..4 {
            harness.press(Key::Backspace);
        }
        assert!(!harness.shows("post 1"), "still folded");
        harness.click(egui::pos2(panel_left + 10.0, block.y));

        // A range goes over the rows as they are seen.
        let robot = harness.row_of("small robot 1");
        harness.click(robot);
        harness.hold(egui::Modifiers::SHIFT);
        let block = harness.row_of("block 1");
        harness.click(block);
        harness.hold(egui::Modifiers::NONE);
        assert_eq!(harness.editor.selection(), [ROBOT, BLOCK]);

        // The selection is dragged as one, one step each.
        let post = harness.row_of("post 1");
        harness.drag_row("small robot 1", post);
        assert_eq!(harness.parent(ROBOT), None, "the block is above the post");
        assert!(
            !harness.shows("Drop here to unparent"),
            "only while dragging"
        );
    }

    #[test]
    fn a_child_is_taken_out_by_a_drop_or_by_the_menu() {
        let mut harness = Harness::new();
        let robot = harness.row_of("small robot 1");
        harness.editor.select(Some(BLOCK));
        harness.editor.toggle_selected(POST);
        harness.settle();
        harness.drag_row("post 1", robot);
        assert_eq!(harness.parent(BLOCK), Some(ROBOT));
        assert_eq!(harness.parent(POST), Some(ROBOT));
        let mut sun = Sun::default();
        harness.editor.undo(&mut harness.scene, &mut sun);
        assert_eq!((harness.parent(BLOCK), harness.parent(POST)), (None, None));
        harness.editor.redo(&mut harness.scene, &mut sun);
        harness.editor.select(None);
        harness.settle();

        let empty = harness.row_of("Environment") + egui::vec2(0.0, 200.0);
        harness.drag_row("post 1", empty);
        assert_eq!(harness.parent(POST), None);
        assert_eq!(harness.parent(BLOCK), Some(ROBOT));

        let block = harness.row_of("block 1");
        let button = |pressed| Event::PointerButton {
            pos: block,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        harness.frame(vec![Event::PointerMoved(block)]);
        harness.frame(vec![button(true)]);
        harness.frame(vec![button(false)]);
        harness.settle();
        let unparent = harness.place_of("Unparent");
        harness.click(unparent);
        assert_eq!(harness.parent(BLOCK), None);
    }

    #[test]
    fn the_console_opens_by_its_button_and_by_backtick() {
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            harness.settle();
            {
                let mut log = log::lock(harness.panels.log);
                log.push(log::Level::Error, "scene", "it broke".to_string());
                log.push(log::Level::Error, "scene", "it broke".to_string());
                log.push(log::Level::Info, "audio", "all well".to_string());
            }
            harness.settle();
            let button = harness.place_of("Console \u{b7} 1 err");
            harness.click(button);
            harness.settle();
            assert_eq!(harness.panels.bottom, Some(Tab::Console), "{layout:?}");
            let line = harness.place_of("\u{d7}2  [scene] it broke");
            harness.place_of("[audio] all well");
            assert!(harness.takes(line), "{layout:?}");
            // A level switched off and a search hide lines.
            let errors = harness.place_of("Errors 1");
            harness.click(errors);
            let texts = harness.frame(Vec::new());
            assert!(!texts.iter().any(|(text, _)| text.contains("it broke")));
            harness.click(errors);
            let search = harness.place_of("Search log");
            harness.click(search);
            harness.frame(vec![Event::Text("WELL".to_string())]);
            let texts = harness.frame(Vec::new());
            assert!(!texts.iter().any(|(text, _)| text.contains("it broke")));
            harness.place_of("[audio] all well");
            // Typed into the search, the key closes nothing.
            harness.press(Key::Backtick);
            assert_eq!(harness.panels.bottom, Some(Tab::Console));
            let clear = harness.place_of("Clear");
            harness.click(clear);
            assert!(log::lock(harness.panels.log).entries().is_empty());
            harness.click(egui::pos2(640.0, 250.0));
            harness.press(Key::Backtick);
            assert_eq!(harness.panels.bottom, None, "{layout:?}");
            harness.press(Key::Backtick);
            assert_eq!(harness.panels.bottom, Some(Tab::Console));
            harness.press_h();
            assert_eq!(harness.frame(Vec::new()).len(), 1, "H hides it too");
            harness.press(Key::Backtick);
            assert_eq!(harness.panels.bottom, Some(Tab::Console));
        }
    }

    #[test]
    fn the_floating_console_keeps_clear_of_the_other_cards() {
        for size in [(853.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)] {
            let mut harness = Harness::floating(size);
            harness.panels.bottom = Some(Tab::Console);
            for n in 0..50 {
                log::lock(harness.panels.log).push(log::Level::Error, "scene", n.to_string());
            }
            harness.editor.select(Some(ROBOT));
            harness.files.save(&harness.scene, harness.sun);
            harness.settle();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
            let console = harness.card(floating::BOTTOM);
            assert!(screen.contains_rect(console), "{size:?}: {console:?}");
            for name in [
                floating::FILE,
                floating::OUTLINER,
                floating::INSPECTOR,
                floating::ERRORS,
                floating::BAR,
            ] {
                let card = harness.card(name);
                assert!(screen.contains_rect(card), "{name} at {size:?}: {card:?}");
                let common = card.intersect(console);
                assert!(!common.is_positive(), "{name} at {size:?}: {card:?}");
            }
            // The newest line is the one in sight.
            harness.place_of("[scene] 49");
        }
    }

    #[test]
    fn playing_empties_the_console_only_when_asked() {
        for clear in [false, true] {
            let mut harness = Harness::new();
            harness.panels.settings.clear_on_play = clear;
            log::lock(harness.panels.log).push(log::Level::Info, "scene", "before".to_string());
            harness.frame(Vec::new());
            harness.editor.start(&mut harness.scene);
            log::lock(harness.panels.log).push(log::Level::Info, "scene", "playing".to_string());
            harness.settle();
            let left = log::lock(harness.panels.log).entries().len();
            assert_eq!(left, if clear { 1 } else { 2 });
        }
    }

    #[test]
    fn ctrl_and_shift_clicks_in_the_list_select_several_and_the_inspector_shares() {
        let mut harness = Harness::new();
        harness.scene.add(ADD_LARGE, SPAWN).expect("room for one");
        harness.settle();
        let robot = harness.place_of("small robot 1");
        harness.click(robot);
        harness.hold(egui::Modifiers::COMMAND);
        let post = harness.place_of("post 1");
        harness.click(post);
        assert_eq!(
            harness.editor.selection(),
            [ROBOT, crate::editor::toy::POST]
        );
        harness.click(post);
        assert_eq!(harness.editor.selection(), [ROBOT]);
        harness.hold(egui::Modifiers::SHIFT);
        let block = harness.place_of("block 1");
        harness.click(block);
        // The range starts at the post, which was clicked last.
        harness.hold(egui::Modifiers::NONE);
        harness.click(robot);
        harness.hold(egui::Modifiers::SHIFT);
        harness.click(post);
        assert_eq!(harness.editor.selection().len(), 4);
        // Two robots share what robots have, shown as one value or as "mixed".
        harness.hold(egui::Modifiers::NONE);
        harness.click(robot);
        harness.hold(egui::Modifiers::COMMAND);
        let large = harness.place_of("large robot 2");
        harness.click(large);
        harness.hold(egui::Modifiers::NONE);
        let second = harness.editor.selected().expect("the large one");
        harness.scene.set_value(second, "speed", Value::Integer(7));
        harness.settle();
        let layout = harness.scene.layout.clone();
        harness.place_of("2 objects");
        harness.place_of("Centre");
        let texts = harness.frame(Vec::new());
        assert!(texts.iter().any(|(text, _)| text == "mixed"), "{texts:?}");
        assert!(!texts.iter().any(|(text, _)| text == "Let it lead"));
        assert_eq!(harness.scene.layout, layout, "showing changes nothing");
        // Both sizes are offered; choosing one gives it to both, as one step.
        let size = harness.place_of("L");
        harness.click(size);
        let large = Value::Choice(1);
        assert_eq!(harness.scene.value(ROBOT, "size"), Some(large));
        assert_eq!(harness.scene.value(second, "size"), Some(large));
        harness.editor.undo(&mut harness.scene, &mut harness.sun);
        assert_eq!(harness.scene.layout, layout);
    }

    #[test]
    fn the_menus_of_a_right_click_duplicate_copy_paste_and_delete() {
        let mut harness = Harness::new();
        let count = harness.scene.layout.len();
        harness.editor.select(Some(BLOCK));
        harness.panels.open_view_menu((500.0, 300.0));
        harness.settle();
        assert_eq!(harness.scene.layout.len(), count);
        let paste = harness.place_of("Paste (Ctrl+V)");
        harness.click(paste);
        assert_eq!(harness.scene.layout.len(), count, "nothing to paste yet");
        let copy = harness.place_of("Copy (Ctrl+C)");
        harness.click(copy);
        assert!(!harness.panels.close_view_menu(), "a choice closes it");
        harness.panels.open_view_menu((500.0, 300.0));
        harness.settle();
        let paste = harness.place_of("Paste (Ctrl+V)");
        harness.click(paste);
        assert_eq!(harness.scene.layout.len(), count + 1);
        harness.panels.open_view_menu((500.0, 300.0));
        harness.settle();
        harness.click(egui::pos2(900.0, 500.0));
        assert!(
            !harness.panels.close_view_menu(),
            "a press beside closes it"
        );
        assert_eq!(harness.scene.layout.len(), count + 1);
        // The row's menu, for the row clicked.
        let post = harness.place_of("post 1");
        for pressed in [true, false] {
            harness.frame(vec![
                Event::PointerMoved(post),
                Event::PointerButton {
                    pos: post,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        harness.settle();
        let duplicate = harness.place_of("Duplicate (Ctrl+D)");
        harness.click(duplicate);
        assert_eq!(harness.scene.layout.len(), count + 2);
    }

    #[test]
    fn h_hides_the_panels_and_leaves_a_way_back() {
        let mut harness = Harness::new();
        harness.press_h();
        assert!(harness.panels.hidden);
        let texts = harness.frame(Vec::new());
        assert_eq!(texts.len(), 1, "{texts:?}");
        let chip = harness.place_of("Show UI (H)");
        harness.press_h();
        assert!(!harness.panels.hidden);
        harness.press_h();
        harness.click(chip);
        assert!(!harness.panels.hidden);
    }

    #[test]
    fn h_typed_into_a_text_field_hides_nothing() {
        let mut harness = Harness::new();
        let search = harness.place_of("Search objects");
        harness.click(search);
        assert!(harness.context.text_edit_focused());
        harness.press_h();
        assert!(!harness.panels.hidden);
    }

    #[test]
    fn a_setting_chosen_in_the_menu_is_saved() {
        let file = std::env::temp_dir().join(format!(
            "arngine-editor-ui-settings-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        let mut harness = Harness::new();
        harness.panels = EditorUi::open(Some(file.clone()));
        for _ in 0..3 {
            harness.frame(Vec::new());
        }
        assert!(!file.exists(), "nothing changed yet");
        let settings = harness.place_of("Settings");
        harness.click(settings);
        let slate = harness.place_of("Slate");
        harness.click(slate);
        assert_eq!(harness.panels.settings.theme, ThemeName::Slate);
        assert_eq!(theme::installed(&harness.context), ThemeName::Slate);
        let saved = editor_settings::load(&file).expect("loads");
        assert_eq!(saved.theme, ThemeName::Slate);
        std::fs::remove_file(file).expect("cleans up");
    }

    #[test]
    fn the_floating_cards_keep_clear_of_each_other() {
        for size in [(853.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)] {
            let mut harness = Harness::floating(size);
            // A full scene, a selected robot (the longest inspector) and a failed Save.
            for _ in 0..MOST_BLOCKS {
                harness.editor.add(&mut harness.scene, ADD_BLOCK, SPAWN);
            }
            harness.editor.select(Some(ROBOT));
            harness.files.save(&harness.scene, harness.sun);
            harness.settle();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
            let names = [
                floating::FILE,
                floating::OUTLINER,
                floating::INSPECTOR,
                floating::ERRORS,
                floating::BAR,
            ];
            let cards = names.map(|name| (name, harness.card(name)));
            for (i, (name, card)) in cards.iter().enumerate() {
                assert!(screen.contains_rect(*card), "{name} at {size:?}: {card:?}");
                assert!(
                    card.width() > 100.0 && card.height() > 20.0,
                    "{name}: {card:?}"
                );
                for (other, rect) in &cards[i + 1..] {
                    let common = card.intersect(*rect);
                    assert!(
                        !common.is_positive(),
                        "{name} {card:?} and {other} {rect:?} at {size:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pointer_is_taken_over_the_cards_and_not_over_the_view() {
        let mut harness = Harness::floating((1280.0, 720.0));
        for name in [
            floating::FILE,
            floating::OUTLINER,
            floating::INSPECTOR,
            // One of the data files could not be read.
            floating::ERRORS,
            floating::BAR,
        ] {
            let centre = harness.card(name).center();
            assert!(harness.takes(centre), "{name}");
        }
        let outliner = harness.card(floating::OUTLINER);
        for view in [
            egui::pos2(640.0, 360.0),
            egui::pos2(800.0, 20.0),
            egui::pos2(outliner.right() + 6.0, outliner.center().y),
            egui::pos2(20.0, 710.0),
        ] {
            assert!(!harness.takes(view), "{view:?}");
        }
        // An open menu takes the pointer too.
        let add = harness.place_of("Add");
        harness.click(add);
        let entry = harness.place_of("Post");
        assert!(harness.takes(entry));
    }

    #[test]
    fn the_menus_of_the_bottom_bar_open_inside_the_window() {
        let mut harness = Harness::floating((853.0, 480.0));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
        for (button, entries) in [
            ("Add", ["Small robot", "Post"]),
            ("Settings", ["Docked", "Light"]),
        ] {
            let at = harness.place_of(button);
            harness.click(at);
            for entry in entries {
                let place = harness.place_of(entry);
                assert!(screen.contains(place), "{entry} at {place:?}");
            }
            harness.click(at);
        }
    }

    #[test]
    fn a_menu_of_the_program_tells_which_entry_was_chosen() {
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            harness.settle();
            let without = harness.frame(Vec::new());
            assert!(!without.iter().any(|(text, _)| text == "Extra"));
            harness
                .panels
                .add_program_menu("Extra", &["First", "Second"]);
            harness.settle();
            let button = harness.place_of("Extra");
            harness.click(button);
            harness.settle();
            assert_eq!(harness.panels.take_chosen(), None);
            let entry = harness.place_of("Second");
            harness.click(entry);
            assert_eq!(harness.panels.take_chosen(), Some((0, 1)), "{layout:?}");
            assert_eq!(harness.panels.take_chosen(), None);
        }
    }

    #[test]
    fn a_card_folds_to_its_title_and_hide_ui_hides() {
        let mut harness = Harness::floating((1280.0, 720.0));
        let open = harness.card(floating::OUTLINER).height();
        let title = harness.place_of("Outliner");
        harness.click(title);
        harness.settle();
        let folded = harness.card(floating::OUTLINER).height();
        assert!(folded < 40.0 && open > 100.0, "{open} then {folded}");
        let hide = harness.place_of("Hide UI");
        harness.click(hide);
        assert!(harness.panels.hidden);
    }

    #[test]
    fn playing_shows_a_stop_chip_and_a_frame_that_leave_the_keys_to_the_game() {
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            for size in [(853.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)] {
                let mut harness = Harness::new();
                harness.panels.settings.layout = layout;
                harness.size = egui::vec2(size.0, size.1);
                harness.settle();
                harness.editor.start(&mut harness.scene);
                harness.settle();
                let layout = harness.scene.layout.clone();
                let texts = harness.frame(Vec::new());
                assert_eq!(texts.len(), 1, "{texts:?}");
                let chip = harness.place_of("Stop (E)");
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
                let play = theme::of(&harness.context).play;
                let framed = harness.shapes(Vec::new()).iter().any(|clipped| {
                    matches!(&clipped.shape, egui::Shape::Rect(rect)
                        if rect.rect == screen
                            && rect.stroke.color == play
                            && rect.stroke.width == play::FRAME_WIDTH)
                });
                assert!(framed, "{layout:?} at {size:?}");
                assert!(harness.takes(chip), "{layout:?} at {size:?}");
                for view in [screen.center(), egui::pos2(1.0, 1.0)] {
                    assert!(!harness.takes(view), "{view:?}");
                }
                for key in [Key::Tab, Key::Tab, Key::Space, Key::Enter, Key::H] {
                    harness.press(key);
                    assert!(!harness.editor.active(), "{key:?}");
                    assert_eq!(harness.context.memory(|memory| memory.focused()), None);
                }
                assert!(!harness.panels.hidden, "H is for edit mode");
                harness.click(chip);
                assert!(harness.editor.active());
                assert_eq!(harness.scene.layout, layout);
                harness.settle();
                harness.place_of("Outliner");
            }
        }
    }

    #[test]
    fn a_hidden_ui_stays_hidden_while_playing() {
        let mut harness = Harness::new();
        harness.press_h();
        harness.editor.start(&mut harness.scene);
        harness.settle();
        assert!(
            harness
                .shapes(Vec::new())
                .iter()
                .all(|clipped| { matches!(clipped.shape, egui::Shape::Noop) })
        );
        assert!(!harness.takes(egui::pos2(640.0, 24.0)));
    }

    #[test]
    fn the_theme_is_given_while_playing_too() {
        let mut harness = Harness::new();
        harness.editor.start(&mut harness.scene);
        harness.panels.settings.theme = ThemeName::Light;
        harness.frame(Vec::new());
        assert_eq!(theme::installed(&harness.context), ThemeName::Light);
    }

    /// Where the Open button is: by its name, or in the floating card, which has icons
    /// only, left of Save at the right end.
    fn open_button(harness: &mut Harness) -> egui::Pos2 {
        if harness.panels.settings.layout == PanelLayout::Docked {
            return harness.place_of("Open");
        }
        let card = harness.card(floating::FILE);
        egui::pos2(card.right() - 7.0 - 28.0 - 4.0 - 14.0, card.center().y)
    }

    #[test]
    fn the_open_menu_lists_the_saved_scenes_and_loads_one() {
        for (layout, size) in [
            (PanelLayout::Docked, (853.0, 480.0)),
            (PanelLayout::Docked, (1280.0, 720.0)),
            (PanelLayout::Float, (853.0, 480.0)),
            (PanelLayout::Float, (1280.0, 720.0)),
        ] {
            let dir = std::env::temp_dir().join(format!(
                "arngine-editor-ui-open-{}-{layout:?}-{}",
                std::process::id(),
                size.0
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            harness.size = egui::vec2(size.0, size.1);
            harness.files = LevelFiles::new(Some(dir.clone()), None, &harness.scene, harness.sun);
            harness.files.name = "plain".to_string();
            harness.files.save(&harness.scene, harness.sun);
            let obstacles = harness.scene.layout.len();
            harness.editor.add(&mut harness.scene, ADD_BLOCK, SPAWN);
            harness.files.name = "walled".to_string();
            harness.files.save(&harness.scene, harness.sun);
            std::fs::write(dir.join("broken.json"), "{").expect("writes");
            harness.settle();
            if layout == PanelLayout::Float {
                let width = harness.card(floating::FILE).width();
                assert!(width <= 220.5, "the card keeps its width: {width}");
            }

            let open = open_button(&mut harness);
            harness.click(open);
            harness.settle();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
            for entry in ["broken", "plain", "walled", "Default scene (Backspace)"] {
                let at = harness.place_of(entry);
                assert!(screen.contains(at), "{entry} at {at:?}, {layout:?}");
                assert!(harness.takes(at), "{entry}");
            }
            // Not read again while the menu is shown.
            std::fs::write(dir.join("later.json"), "{").expect("writes");
            let texts = harness.frame(Vec::new());
            assert!(!texts.iter().any(|(text, _)| text == "later"), "{texts:?}");

            let plain = harness.place_of("plain");
            harness.click(plain);
            assert_eq!(harness.scene.layout.len(), obstacles);
            assert_eq!(harness.files.name, "plain");
            let texts = harness.frame(Vec::new());
            assert!(!texts.iter().any(|(text, _)| text == "walled"), "closed");

            // Opened again it is read again; a broken file changes nothing.
            harness.settle();
            let open = open_button(&mut harness);
            harness.click(open);
            harness.settle();
            harness.place_of("later");
            let broken = harness.place_of("broken");
            let layout = harness.scene.layout.clone();
            harness.click(broken);
            assert!(harness.files.message().is_some_and(|m| m.error));
            assert_eq!(harness.files.name, "plain");
            assert_eq!(harness.scene.layout, layout);
            std::fs::remove_dir_all(&dir).expect("cleans up");
        }
    }

    #[test]
    fn a_long_list_of_scenes_stays_in_the_window() {
        let dir =
            std::env::temp_dir().join(format!("arngine-editor-ui-many-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("creates");
        for n in 0..60 {
            std::fs::write(dir.join(format!("scene-{n:02}.json")), "{").expect("writes");
        }
        let mut harness = Harness::new();
        harness.size = egui::vec2(853.0, 480.0);
        harness.files = LevelFiles::new(Some(dir.clone()), None, &harness.scene, harness.sun);
        harness.settle();
        let open = open_button(&mut harness);
        harness.click(open);
        harness.settle();
        // Below the list, and still in sight.
        let default = harness.place_of("Default scene (Backspace)");
        assert!(default.y < harness.size.y, "{default:?}");
        let first = harness.place_of("scene-00");
        assert!(first.y > 0.0 && first.y < default.y, "{first:?}");
        std::fs::remove_dir_all(&dir).expect("cleans up");
    }

    #[test]
    fn the_number_keys_choose_the_tool_outside_text_fields() {
        let mut harness = Harness::new();
        assert_eq!(harness.editor.tool, Tool::Move);
        harness.press(Key::Num1);
        assert_eq!(harness.editor.tool, Tool::Select);
        harness.press(Key::Num3);
        assert_eq!(harness.editor.tool, Tool::Rotate);
        harness.press(Key::Num2);
        assert_eq!(harness.editor.tool, Tool::Move);
        let search = harness.place_of("Search objects");
        harness.click(search);
        harness.press(Key::Num1);
        assert_eq!(harness.editor.tool, Tool::Move);
    }

    #[test]
    fn the_fields_of_a_kind_are_drawn_and_changed_by_its_description() {
        let mut harness = Harness::new();
        harness.editor.select(Some(ROBOT));
        harness.settle();
        for text in ["Body", "Size", "It leads", "Work", "Speed", "Arms", "M"] {
            harness.place_of(text);
        }
        let large = harness.place_of("L");
        harness.click(large);
        let value = |harness: &Harness, name| harness.scene.value(ROBOT, name);
        assert_eq!(value(&harness, "size"), Some(Value::Choice(1)));
        harness.place_of("large robot 1");
        // A number is dragged; the whole drag is one undo step.
        let speed = harness.place_of("Speed") + vec2(100.0, 0.0);
        let button = |at, pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        harness.frame(vec![Event::PointerMoved(speed)]);
        harness.frame(vec![button(speed, true)]);
        for step in 1..=5 {
            let at = speed + vec2(8.0 * step as f32, 0.0);
            harness.frame(vec![Event::PointerMoved(at)]);
        }
        harness.frame(vec![button(speed + vec2(40.0, 0.0), false)]);
        harness.frame(Vec::new());
        let Some(Value::Integer(dragged)) = value(&harness, "speed") else {
            panic!("a number");
        };
        assert!(dragged > 10, "{dragged}");
        let mut sun = harness.sun;
        harness.editor.undo(&mut harness.scene, &mut sun);
        assert_eq!(value(&harness, "speed"), Some(Value::Integer(0)));
        harness.editor.undo(&mut harness.scene, &mut sun);
        assert_eq!(value(&harness, "size"), Some(Value::Choice(0)));
        assert!(!harness.editor.can_undo());
        // Another robot can be made to lead instead; the list marks it.
        harness.editor.add(&mut harness.scene, ADD_LARGE, SPAWN);
        let added = harness.editor.selected().expect("selected");
        harness.settle();
        let lead = harness.place_of("Let it lead");
        harness.click(lead);
        assert_eq!(harness.scene.value(added, "leads"), Some(Value::Flag(true)));
        assert_eq!(value(&harness, "leads"), Some(Value::Flag(false)));
        let (tag, row) = (harness.place_of("leads"), harness.place_of("large robot 2"));
        // The name is in the list and in the inspector's title; the list is drawn first.
        assert!((tag.y - row.y).abs() < 3.0, "{tag:?} {row:?}");
    }

    /// The browser of `temp`, open, without threads and with a silent output.
    fn browsing(harness: &mut Harness, temp: &Temp) {
        harness.panels.browser = Browser::new(AssetIndex::scanned(temp.roots()));
        harness.panels.browser.preview = preview::Preview::with(Audio::silent());
        harness.panels.bottom = Some(Tab::Assets);
        harness.settle();
    }

    fn drawn(harness: &mut Harness, wanted: &str) -> bool {
        let texts = harness.frame(Vec::new());
        texts.iter().any(|(text, _)| text == wanted)
    }

    #[test]
    fn the_browser_opens_by_its_button_and_by_b_and_takes_the_pointer() {
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            let temp = Temp::new(&format!("open-{layout:?}"));
            temp.write("assets/a.txt", b"1");
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            harness.panels.browser = Browser::new(AssetIndex::scanned(temp.roots()));
            harness.settle();
            let button = harness.place_of("Assets");
            harness.click(button);
            harness.settle();
            assert_eq!(harness.panels.bottom, Some(Tab::Assets), "{layout:?}");
            let folder = harness.place_of("assets");
            assert!(harness.takes(folder), "{layout:?}");
            harness.click(folder);
            harness.place_of("a.txt");
            // The other tab takes its place.
            let console = harness.place_of("Console");
            harness.click(console);
            assert_eq!(harness.panels.bottom, Some(Tab::Console));
            harness.press(Key::B);
            assert_eq!(harness.panels.bottom, Some(Tab::Assets));
            // Typed into the search, the key closes nothing.
            harness.settle();
            let search = harness.place_of("Search files");
            harness.click(search);
            harness.press(Key::B);
            assert_eq!(harness.panels.bottom, Some(Tab::Assets));
            harness.click(egui::pos2(640.0, 250.0));
            harness.press(Key::B);
            assert_eq!(harness.panels.bottom, None, "{layout:?}");
            harness.press(Key::B);
            harness.press_h();
            assert_eq!(harness.frame(Vec::new()).len(), 1, "H hides it too");
        }
    }

    #[test]
    fn the_browser_follows_the_files_and_marks_a_broken_model() {
        let temp = Temp::new("follows");
        temp.write("assets/broken.glb", b"1");
        let mut harness = Harness::new();
        browsing(&mut harness, &temp);
        let folder = harness.place_of("assets");
        harness.click(folder);
        harness.place_of("broken.glb");
        harness.place_of("reading");
        let entry = harness.panels.browser.index.entries()[0].clone();
        let update = crate::asset_index::Update::Model {
            path: entry.path,
            stamp: entry.stamp,
            state: Err("not a model".to_string()),
        };
        harness.panels.browser.index.apply(update);
        harness.settle();
        harness.place_of("does not load");

        temp.write("assets/sounds/s.wav", b"1");
        std::fs::remove_file(temp.0.join("assets/broken.glb")).expect("removes");
        harness.panels.browser.index.rescan();
        harness.settle();
        assert!(!drawn(&mut harness, "broken.glb"));
        let sounds = harness.place_of("sounds");
        harness.click(sounds);
        harness.place_of("s.wav");
        // Its folder goes: the one above it is shown.
        std::fs::remove_dir_all(temp.0.join("assets/sounds")).expect("removes");
        temp.write("assets/b.txt", b"1");
        harness.panels.browser.index.rescan();
        harness.settle();
        harness.place_of("b.txt");
    }

    #[test]
    fn a_long_list_draws_only_the_rows_in_sight() {
        let temp = Temp::new("long");
        for n in 0..1000 {
            temp.write(&format!("assets/f{n:04}.txt"), b"");
        }
        let mut harness = Harness::new();
        browsing(&mut harness, &temp);
        let folder = harness.place_of("assets");
        harness.click(folder);
        let texts = harness.frame(Vec::new());
        let rows = texts.iter().filter(|(text, _)| text.ends_with(".txt"));
        let rows = rows.count();
        assert!(rows > 0 && rows < 30, "{rows}");
    }

    #[test]
    fn a_double_click_on_a_scene_opens_it_as_the_menu_does() {
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            let temp = Temp::new(&format!("level-{layout:?}"));
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            let dir = temp.0.join("scenes");
            harness.files = LevelFiles::new(Some(dir), None, &harness.scene, harness.sun);
            harness.files.name = "plain".to_string();
            harness.files.save(&harness.scene, harness.sun);
            let obstacles = harness.scene.layout.len();
            harness.editor.add(&mut harness.scene, ADD_BLOCK, SPAWN);
            browsing(&mut harness, &temp);
            let folder = harness.place_of("scenes");
            harness.click(folder);
            let level = harness.place_of("plain.json");
            // Or egui would count the click on the folder, and this would be a third one.
            for _ in 0..30 {
                harness.frame(Vec::new());
            }
            harness.click(level);
            assert_eq!(harness.scene.layout.len(), obstacles + 1, "one click");
            harness.click(level);
            assert_eq!(harness.scene.layout.len(), obstacles, "{layout:?}");
            assert_eq!(harness.files.name, "plain");
            let mut sun = harness.sun;
            harness.editor.undo(&mut harness.scene, &mut sun);
            assert_eq!(harness.scene.layout.len(), obstacles + 1);
        }
    }

    fn pointer(at: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Presses on the row of `name` and moves to `to` without letting go; returns what is
    /// drawn then.
    fn drag_row(harness: &mut Harness, name: &str, to: egui::Pos2) -> Vec<(String, egui::Pos2)> {
        let from = harness.place_of(name);
        harness.frame(vec![Event::PointerMoved(from)]);
        harness.frame(vec![pointer(from, true)]);
        harness.frame(vec![Event::PointerMoved(to)]);
        harness.frame(Vec::new())
    }

    #[test]
    fn a_model_dragged_into_the_view_is_dropped_there_and_nowhere_else() {
        // Where the test camera sees ground, and where only the panel is.
        let view = egui::pos2(640.0, 400.0);
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            let temp = Temp::new(&format!("drag-{layout:?}"));
            temp.write("assets/crate.glb", b"1");
            let mut harness = Harness::new();
            harness.panels.settings.layout = layout;
            browsing(&mut harness, &temp);
            let folder = harness.place_of("assets");
            harness.click(folder);

            let texts = drag_row(&mut harness, "crate.glb", view);
            let hint = |texts: &[(String, egui::Pos2)]| {
                texts.iter().any(|(text, _)| text == "Release to place")
            };
            assert!(hint(&texts), "{texts:?}");
            assert!(harness.context.egui_is_using_pointer(), "not the program's");
            assert_eq!(harness.panels.take_dropped(), None, "still held");
            harness.frame(vec![pointer(view, false)]);
            let dropped = Some(("crate.glb".to_string(), (640.0, 400.0)));
            assert_eq!(harness.panels.take_dropped(), dropped, "{layout:?}");
            assert_eq!(harness.panels.dragging, None);
            assert_eq!(harness.panels.placing(), None);

            // Over the panel it came from.
            harness.settle();
            let back = harness.place_of("crate.glb") + egui::vec2(60.0, 0.0);
            drag_row(&mut harness, "crate.glb", back);
            harness.frame(vec![pointer(back, false)]);
            assert_eq!(harness.panels.take_dropped(), None, "{layout:?}");

            // Esc, then letting go over the view.
            harness.settle();
            drag_row(&mut harness, "crate.glb", view);
            assert!(harness.panels.stop_placing(), "the window's Esc is used");
            harness.frame(vec![pointer(view, false)]);
            assert_eq!(harness.panels.take_dropped(), None);

            harness.settle();
            drag_row(&mut harness, "crate.glb", view);
            harness.press(Key::Escape);
            harness.frame(vec![pointer(view, false)]);
            assert_eq!(harness.panels.take_dropped(), None);
        }
    }

    #[test]
    fn a_folder_of_the_tree_shows_its_files_and_opens_and_closes() {
        let temp = Temp::new("tree");
        temp.write("assets/models/parts/a.txt", b"1");
        temp.write("assets/top.txt", b"1");
        let mut harness = Harness::new();
        browsing(&mut harness, &temp);
        // `models` is in the tree, as `assets` begins open; `parts` is not yet.
        assert!(drawn(&mut harness, "models"));
        assert!(!drawn(&mut harness, "parts"));
        let models = harness.place_of("models");
        harness.click(models);
        assert!(drawn(&mut harness, "parts"), "the list shows the folder");
        let parts = harness.place_of("parts");
        harness.click(parts);
        harness.settle();
        harness.place_of("a.txt");
        assert!(!drawn(&mut harness, "top.txt"));
    }

    #[test]
    fn a_sound_has_a_play_button_and_no_output_is_no_error() {
        let temp = Temp::new("sound");
        temp.write("assets/s.wav", b"1");
        let mut harness = Harness::new();
        browsing(&mut harness, &temp);
        let folder = harness.place_of("assets");
        harness.click(folder);
        let name = harness.place_of("s.wav");
        // The button is at the left edge of the row, left of the name.
        harness.click(egui::pos2(name.x - 34.0, name.y));
        harness.settle();
        harness.place_of("No sound output");
        assert_eq!(harness.panels.browser.preview.current(), None);
        assert!(log::lock(harness.panels.log).entries().is_empty());
    }

    #[test]
    fn zones_are_listed_only_when_there_are_some_and_can_be_chosen() {
        let mut harness = Harness::new();
        let texts = harness.frame(Vec::new());
        assert!(!texts.iter().any(|(text, _)| text.starts_with("ZONES")));
        let zones = [a_zone()];
        harness.scene.world.load_passive(&zones, Default::default());
        harness.settle();
        harness.place_of("ZONES  1 / 64");
        let row = harness.place_of("finish");
        harness.click(row);
        let id = harness.editor.selected().expect("the zone");
        assert_eq!(
            editor::view(&harness.scene, id).map(|z| z.pose),
            Some(zones[0].pose)
        );
        harness.place_of("Yaw");
        harness.editor.delete(&mut harness.scene);
        assert!(harness.scene.world.passive.zones.is_empty());
    }

    #[test]
    fn a_zone_is_added_from_the_menu_and_named_in_the_inspector() {
        let mut harness = Harness::new();
        let add = harness.place_of("Add");
        harness.click(add);
        let entry = harness.place_of("Zone");
        harness.click(entry);
        let id = harness.editor.selected().expect("the new zone");
        let name = |harness: &Harness| {
            let zones = &harness.scene.world.passive.zones;
            zones.get(id).map(|zone| zone.name.clone())
        };
        assert_eq!(name(&harness).as_deref(), Some("zone"));
        harness.settle();
        harness.place_of("Size");
        let type_name = |harness: &mut Harness, text: &str| {
            // The field is the last place that shows the name: the list is left of it.
            let texts = harness.frame(Vec::new());
            let found = texts.iter().filter(|(shown, _)| shown == "zone");
            let at = found
                .max_by(|a, b| a.1.x.total_cmp(&b.1.x))
                .expect("shown")
                .1;
            harness.click(at);
            harness.hold(egui::Modifiers::COMMAND);
            harness.frame(vec![Event::Key {
                key: Key::A,
                physical_key: Some(Key::A),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]);
            harness.hold(egui::Modifiers::NONE);
            harness.frame(vec![Event::Text(text.to_string())]);
        };
        type_name(&mut harness, "finish");
        assert_eq!(name(&harness).as_deref(), Some("zone"), "not while typing");
        harness.press(Key::Enter);
        assert_eq!(name(&harness).as_deref(), Some("finish"));
        harness.editor.undo(&mut harness.scene, &mut harness.sun);
        assert_eq!(name(&harness).as_deref(), Some("zone"));

        // Selecting something else gives the typed name too.
        harness.settle();
        type_name(&mut harness, "pit");
        harness.editor.select(Some(BLOCK));
        harness.settle();
        assert_eq!(name(&harness).as_deref(), Some("pit"));
    }
}
