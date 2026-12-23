//! The panels of the editor (spec section 3.12): a toolbar, the object list, the
//! inspector and a status bar. It only reads and calls `Editor`, `CarSim`, `Sun` and
//! `SceneFiles`; the rules (limits, what moves, file checks) stay in those.

mod floating;
mod gizmo;
mod icons;
mod inspector;
mod outliner;
mod play;
mod settings;
mod status;
mod theme;
mod toolbar;
mod widgets;

use std::path::PathBuf;

use egui::{Align2, Area, Event, Frame, Key, Margin, Panel, ScrollArea, Ui, vec2};
use glam::Vec3;

use crate::car::CarSim;
use crate::car_params::CarFiles;
use crate::editor::Editor;
use crate::editor::gizmo::{Camera, GizmoView, Tool};
use crate::editor_settings::{self, PanelLayout, Settings, ThemeName};
use crate::scene_file::SceneFiles;
use crate::sun::Sun;
use icons::Icon;
use widgets::IconButton;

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
pub struct Model<'a> {
    pub editor: &'a mut Editor,
    pub sim: &'a mut CarSim,
    pub sun: &'a mut Sun,
    pub files: &'a mut SceneFiles,
    pub car_data: &'a CarFiles,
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
}

impl EditorUi {
    /// With the settings of `file`; `None` remembers nothing. A broken file logs one
    /// error line and the defaults are used.
    pub fn open(file: Option<PathBuf>) -> Self {
        let loaded = file.as_deref().map(editor_settings::load);
        let settings = match loaded {
            Some(Ok(settings)) => settings,
            Some(Err(error)) => {
                eprintln!("error: cannot read the editor settings, using the defaults: {error}");
                Settings::default()
            }
            None => Settings::default(),
        };
        Self {
            settings,
            stored: settings,
            file,
            hidden: false,
        }
    }

    /// Draws the panels of one frame; while the scene is played, only the way back to the
    /// editor.
    pub fn show(&mut self, root: &mut Ui, model: Model<'_>, frame: FrameContext) -> Actions {
        let mut actions = Actions::default();
        if theme::installed(root.ctx()) != self.settings.theme {
            theme::install(root.ctx(), self.settings.theme);
            root.set_style(root.ctx().global_style());
        }
        if !model.editor.active() {
            // H hides this too: E still goes back.
            if !self.hidden {
                play::show(root, model.editor);
            }
            return actions;
        }
        if key_pressed(root, Key::H) {
            self.hidden = !self.hidden;
        }
        if !self.hidden {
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
            sim,
            sun,
            files,
            car_data,
        } = model;
        let model = Model {
            editor: &mut *editor,
            sim: &mut *sim,
            sun,
            files,
            car_data,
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
        editor.set_gizmo_view(GizmoView {
            shown: !self.hidden,
            snap: self.settings.snap,
            scale: root.ctx().pixels_per_point(),
        });
        gizmo::draw(root, editor, sim, &frame.camera);
        // A field being dragged is one undo step; a new press starts the next one.
        if root.input(|i| !i.pointer.any_down() || i.pointer.any_pressed()) {
            editor.commit();
        }
        self.remember();
        actions
    }

    /// Panels along the edges of the window.
    fn docked(
        &mut self,
        root: &mut Ui,
        model: Model<'_>,
        frame: FrameContext,
        actions: &mut Actions,
    ) {
        let Model {
            editor,
            sim,
            sun,
            files,
            car_data,
        } = model;
        let fill = theme::of(root.ctx()).panel;
        let bar = Frame::NONE.fill(fill).inner_margin(Margin::symmetric(8, 5));
        let side = Frame::NONE.fill(fill);
        Panel::top("editor toolbar").frame(bar).show(root, |ui| {
            toolbar::show(ui, editor, sim, sun, files, frame.spawn, &mut self.settings);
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
                outliner::show(ui, editor, sim, true);
            });
        Panel::right("editor inspector")
            .resizable(true)
            .default_size(INSPECTOR_WIDTH)
            .size_range(SIDE_WIDTHS)
            .frame(side)
            .show(root, |ui| {
                panel_title(ui, "Inspector");
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    inspector::show(ui, editor, sim, sun, car_data, actions);
                });
            });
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
            eprintln!("error: cannot save the editor settings: {error}");
        }
    }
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
    use glam::Quat;

    use super::*;
    use crate::car::{MAX_OBSTACLES, ObstacleKind};
    use crate::car_type::CarType;
    use crate::editor::Object;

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
        for (settings, size) in cases {
            let context = egui::Context::default();
            install_theme(&context);
            let mut panels = EditorUi::open(None);
            panels.settings = settings;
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
                pose.position = Vec3::new(-3.000_111, 9.0, 4.0);
                sim.place_obstacle(sim.layout().obstacles[0].id, pose);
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
                                camera: test_camera(),
                            };
                            let model = Model {
                                editor: &mut editor,
                                sim: &mut sim,
                                sun: &mut sun,
                                files: &mut files,
                                car_data: &data,
                            };
                            let actions = panels.show(ui, model, frame);
                            assert_eq!(actions, Actions::default());
                            let view = ui.available_rect_before_wrap();
                            if settings.layout == PanelLayout::Docked {
                                let sides = OUTLINER_WIDTH + INSPECTOR_WIDTH;
                                assert!(view.width() >= size.0 - sides - 8.0, "{view:?}");
                                assert!(view.height() >= size.1 / 2.0, "{view:?}");
                            } else {
                                // The cards float: the 3D view is the whole window.
                                assert_eq!(view.size(), egui::vec2(size.0, size.1));
                            }
                        })
                        .drop_without_applying_deltas();
                }
                assert_eq!(
                    sim.state_hash(),
                    hash,
                    "{object:?} at {size:?} with {settings:?}"
                );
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
        let mut panels = EditorUi::open(None);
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
                    camera: test_camera(),
                };
                let model = Model {
                    editor: &mut editor,
                    sim: &mut sim,
                    sun: &mut sun,
                    files: &mut files,
                    car_data: &data,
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

    /// The editor's UI alone, fed with input events.
    struct Harness {
        context: egui::Context,
        panels: EditorUi,
        sim: CarSim,
        editor: Editor,
        sun: Sun,
        files: SceneFiles,
        data: CarFiles,
        size: egui::Vec2,
    }

    impl Harness {
        fn new() -> Self {
            let context = egui::Context::default();
            install_theme(&context);
            let mut sim = CarSim::new();
            let mut editor = Editor::default();
            editor.toggle();
            let sun = Sun::default();
            let files = SceneFiles::new(None, None, &sim, sun);
            let data = CarFiles::start(None, &mut sim);
            let mut harness = Self {
                context,
                panels: EditorUi::open(None),
                sim,
                editor,
                sun,
                files,
                data,
                size: egui::vec2(1280.0, 720.0),
            };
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
                    spawn: Spawn {
                        at: Vec3::ZERO,
                        facing: Vec3::X,
                    },
                    seconds: 1.0 / 60.0,
                    camera: test_camera(),
                };
                let model = Model {
                    editor: &mut self.editor,
                    sim: &mut self.sim,
                    sun: &mut self.sun,
                    files: &mut self.files,
                    car_data: &self.data,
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

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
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
            // A full scene, a selected car (the longest inspector) and a failed Save.
            let car = harness.sim.layout().cars[0].id;
            for _ in 0..MAX_OBSTACLES {
                harness
                    .editor
                    .add(&mut harness.sim, ObstacleKind::Wall, Vec3::ZERO);
            }
            harness.editor.select(Some(Object::Car(car)));
            harness.files.save(&harness.sim, harness.sun);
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
            // Without an assets folder the car data reports errors.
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
        let entry = harness.place_of("Low block");
        assert!(harness.takes(entry));
    }

    #[test]
    fn the_menus_of_the_bottom_bar_open_inside_the_window() {
        let mut harness = Harness::floating((853.0, 480.0));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size);
        for (button, entries) in [
            ("Add", ["Sedan", "Low block"]),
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
                harness.editor.start(&mut harness.sim);
                harness.settle();
                let hash = harness.sim.state_hash();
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
                assert_eq!(harness.sim.state_hash(), hash);
                harness.settle();
                harness.place_of("Outliner");
            }
        }
    }

    #[test]
    fn a_hidden_ui_stays_hidden_while_playing() {
        let mut harness = Harness::new();
        harness.press_h();
        harness.editor.start(&mut harness.sim);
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
        harness.editor.start(&mut harness.sim);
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
            harness.files = SceneFiles::new(Some(dir.clone()), None, &harness.sim, harness.sun);
            harness.files.name = "plain".to_string();
            harness.files.save(&harness.sim, harness.sun);
            let obstacles = harness.sim.layout().obstacles.len();
            harness
                .editor
                .add(&mut harness.sim, ObstacleKind::Wall, Vec3::ZERO);
            harness.files.name = "walled".to_string();
            harness.files.save(&harness.sim, harness.sun);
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
            assert_eq!(harness.sim.layout().obstacles.len(), obstacles);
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
            let hash = harness.sim.state_hash();
            harness.click(broken);
            assert!(harness.files.message().is_some_and(|m| m.error));
            assert_eq!(harness.files.name, "plain");
            assert_eq!(harness.sim.state_hash(), hash);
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
        harness.files = SceneFiles::new(Some(dir.clone()), None, &harness.sim, harness.sun);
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
}
