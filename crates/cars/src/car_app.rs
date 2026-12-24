//! The car crash prototype (`--car`, spec section 3.12) as a program of the engine's window
//! (`app::App`): the car scene, its renderer, the editor and its panels, scene files, the
//! car data files and the car keys. It moves to the car crate at step 7 of
//! `docs/PLAN_ENGINE_SPLIT.md`.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use winit::window::Window;

use crate::car::{self, CarEvent, CarSim, MAX_CARS};
#[cfg(feature = "editor")]
use crate::car_editor::{self, Editor, LaunchKey, SceneFiles};
use crate::car_model::CarLibrary;
use crate::car_params::CarFiles;
use crate::car_profile::{Profile, RenderStats};
use crate::car_renderer::{self, CarRenderer};
use crate::car_type::CarType;
use crate::hooks::{CarHooks, FrameInfo};
use crate::parts::PartState;
use crate::scene_file::SceneData;
use crate::vehicle::CarInput;
use engine::module::app::{App, KeyPress, RunReport};
use engine::module::assets::Folders;
#[cfg(feature = "editor")]
use engine::module::editor::Spawn;
#[cfg(feature = "editor")]
use engine::module::editor::keys::{self, Pressed};
#[cfg(feature = "editor")]
use engine::module::editor_ui::{self, DataReport};
use engine::module::fly_camera::{self, FlyInput};
use engine::module::gpu::{Gpu, RenderOptions};
use engine::module::hot_reload::{FileSet, ReadyChanges, WatchList};
use engine::module::input::{Binding, Input, KeyCode};
use engine::module::log;
use engine::module::render;
use engine::module::sun::Sun;
use engine::module::ui_layer::UiLayer;

mod stage;

pub use stage::Cars;

// The held actions of the car scene. The arrows drive but do not fly: in edit mode they are
// editor commands.
const THROTTLE: &str = "throttle";
const REVERSE: &str = "reverse";
const LEFT: &str = "left";
const RIGHT: &str = "right";
const HANDBRAKE: &str = "handbrake";

const BINDINGS: &[Binding] = &{
    let [forward, back, left, right, up, fast] = fly_camera::BINDINGS;
    [
        Binding::new(THROTTLE, &[KeyCode::KeyW, KeyCode::ArrowUp]),
        Binding::new(REVERSE, &[KeyCode::KeyS, KeyCode::ArrowDown]),
        Binding::new(LEFT, &[KeyCode::KeyA, KeyCode::ArrowLeft]),
        Binding::new(RIGHT, &[KeyCode::KeyD, KeyCode::ArrowRight]),
        Binding::new(HANDBRAKE, &[KeyCode::Space]),
        forward,
        back,
        left,
        right,
        up,
        fast,
    ]
};

fn car_input(input: &Input) -> CarInput {
    CarInput {
        throttle: input.down(THROTTLE),
        reverse: input.down(REVERSE),
        left: input.down(LEFT),
        right: input.down(RIGHT),
        handbrake: input.down(HANDBRAKE),
    }
}

/// What the car scene measured, for `--frames` and `--profile`.
#[derive(Debug, Default)]
pub struct CarMeasurements {
    /// Of the car renderer, if it was asked to measure.
    pub render: Option<Box<RenderStats>>,
    /// Of the car simulation, if it was asked to measure.
    pub sim: Option<Box<Profile>>,
    /// Names of the cars at the end, by index.
    pub car_names: Vec<String>,
}

impl CarMeasurements {
    /// The car measurements in `report`, if the car scene made it.
    pub fn take(report: &mut RunReport) -> Option<Self> {
        let measured = report.measurements.take()?;
        measured.downcast().ok().map(|boxed| *boxed)
    }
}

/// The car scene. The renderer is created once the window exists.
pub struct CarApp {
    sim: CarSim,
    renderer: Option<Box<CarRenderer>>,
    /// The sun the scene starts with.
    sun: Sun,
    #[cfg(feature = "editor")]
    editor: Editor,
    /// The file panel.
    #[cfg(feature = "editor")]
    files: SceneFiles,
    /// The car data files of all types, hot reloaded.
    car_files: CarFiles,
    /// The models of the car types, for when the editor changes the type.
    library: CarLibrary,
    /// Code outside the engine that follows the scene (`hooks`).
    hooks: Box<dyn CarHooks>,
    #[cfg(feature = "editor")]
    panels: editor_ui::EditorUi,
    /// The folder of the scene files.
    #[cfg(feature = "editor")]
    scenes: Option<PathBuf>,
    /// What a game (`stage`) holds in each car in the coming step.
    commands: [Option<CarInput>; MAX_CARS],
    /// A game has loaded a level, so putting it back launches the cars.
    level_launches: bool,
}

impl CarApp {
    /// `scene` is the scene file given at start (`--scene`) and where it came from; `sim`
    /// must already be started with it (`SceneData::start`). Its launch setting and sun are
    /// taken over here. `car_files` is where `sim` took its car data from. `hooks` follow
    /// the scene from outside the engine (`hooks::NoHooks` for none); they are dropped when
    /// the window has closed.
    pub fn new(
        sim: CarSim,
        scene: Option<(&Path, &SceneData)>,
        car_files: CarFiles,
        hooks: Box<dyn CarHooks>,
        folders: &Folders,
    ) -> Self {
        let sun = scene.map_or_else(Sun::default, |(_, data)| data.sun);
        #[cfg(feature = "editor")]
        let files = SceneFiles::new(
            folders.scenes.clone(),
            scene.map(|(path, _)| path),
            &sim,
            sun,
        );
        let library = CarLibrary::new(folders.assets.clone(), &sim);
        Self {
            sim,
            renderer: None,
            sun,
            #[cfg(feature = "editor")]
            editor: Editor::default(),
            #[cfg(feature = "editor")]
            files,
            car_files,
            library,
            hooks,
            #[cfg(feature = "editor")]
            panels: editor_ui::EditorUi::open(folders.editor_settings.clone()).browsing(folders),
            #[cfg(feature = "editor")]
            scenes: folders.scenes.clone(),
            commands: [None; MAX_CARS],
            level_launches: false,
        }
    }

    /// Whether edit mode has paused the scene.
    fn editing(&self) -> bool {
        #[cfg(feature = "editor")]
        let editing = self.editor.active();
        #[cfg(not(feature = "editor"))]
        let editing = false;
        editing
    }

    /// Runs one fixed step, unless edit mode has paused the scene.
    fn advance(&mut self, input: CarInput) {
        if self.editing() {
            return;
        }
        self.sim.step(input);
        self.after_step();
    }

    /// Tells the hooks and the user what a step did.
    fn after_step(&mut self) {
        self.hooks.after_step(self.sim.view());
        while let Some(hit) = self.sim.take_hit_report() {
            let who = match hit.other_car {
                Some(other) => {
                    format!(
                        "{} against {}, ",
                        self.sim.car_name(hit.car),
                        self.sim.car_name(other)
                    )
                }
                None => String::new(),
            };
            log::info(
                "car",
                format_args!(
                    "{who}hit at {:.1} m/s, {} zone, crushed {:.2} m over {} steps",
                    hit.speed, hit.zone, hit.depth, hit.steps
                ),
            );
        }
        while let Some(event) = self.sim.take_event() {
            log_car_event(event);
        }
    }

    /// Rebuilds the car for the type the layout asks for, if it is another one than the
    /// car's.
    fn sync_car_type(&mut self) {
        if let Some(car_type) = self.library.sync(&mut self.sim, &self.car_files) {
            log::info("car", format_args!("car rebuilt as {}", car_type.name()));
        }
    }

    /// Gives the car scene the assets of every car type, so that the editor can add, load
    /// and bring back cars. Each model is read once.
    fn provide_assets(&mut self) {
        self.library
            .provide(&mut self.sim, CarType::all(), &self.car_files);
    }

    /// Handles a key that the car scene adds to the editor's. Returns the new status line if
    /// the key was one.
    #[cfg(feature = "editor")]
    fn car_key(&mut self, key: KeyCode, repeat: bool) -> Option<String> {
        let Self { sim, editor, .. } = self;
        match key {
            // Edit mode leaves Tab to the panels (focus); the driver switches cars in run mode.
            KeyCode::Tab if !repeat && !editor.active() => {
                sim.cycle_driven();
                if sim.car_count() > 1 {
                    log::info(
                        "car",
                        format_args!("driving {}", sim.car_name(sim.driven_index())),
                    );
                }
            }
            _ => car_editor::launch_key(editor, sim, launch_key(key)?),
        }
        Some(editor.status(sim))
    }

    /// Without the editor: R, Enter and Tab as they work with it while driving.
    #[cfg(not(feature = "editor"))]
    fn car_key(&mut self, key: KeyCode, repeat: bool) {
        match key {
            _ if repeat => {}
            KeyCode::KeyR => self.sim.reset(),
            KeyCode::Enter | KeyCode::NumpadEnter => {
                self.sim.reset();
                self.sim.launch_all();
            }
            KeyCode::Tab => self.sim.cycle_driven(),
            KeyCode::KeyC => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.centre_view(glam::Vec3::ZERO);
                }
            }
            _ => {}
        }
    }
}

impl App for CarApp {
    fn bindings(&self) -> &'static [Binding] {
        BINDINGS
    }

    /// The scene and the car shader and the data files of all car types, whatever is driven, in the
    /// order of the car list.
    fn watch_list(&self) -> WatchList {
        WatchList {
            shaders: vec![render::SHADER_FILE, car_renderer::SHADER_FILE],
            files: CarType::all()
                .map(|car_type| PathBuf::from(car_type.data_file()))
                .collect(),
        }
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        let mut new = CarRenderer::new(window, options, assets_dir, self.sim.view())?;
        if measure {
            new.enable_stats(start.elapsed());
        }
        *new.sun_mut() = self.sun;
        self.renderer = Some(Box::new(new));
        Ok(())
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.renderer.as_mut().map(|r| r.gpu_mut())
    }

    fn ready(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.ready())
    }

    fn step(&mut self, input: &Input) {
        self.advance(car_input(input));
    }

    fn scripted_step(&mut self, tick: u64) {
        self.advance(car::scripted_input(tick));
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.fly(FlyInput::held(input), seconds);
        }
        if self.editing() {
            self.provide_assets();
        }
    }

    #[cfg(feature = "editor")]
    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        Some(editor_ui::install_theme)
    }

    #[cfg(feature = "editor")]
    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        let Self {
            sim,
            renderer: Some(renderer),
            editor,
            files,
            car_files,
            panels,
            ..
        } = self
        else {
            return false;
        };
        let before = car_editor::summary(editor, sim);
        // The sun is edited on a copy, because the renderer also lends its device.
        let mut sun = *renderer.sun_mut();
        let spawn = Spawn {
            at: renderer.look_point(),
            facing: renderer
                .last_view()
                .map_or(glam::Vec3::X, |(eye, target)| target - eye),
        };
        let frame = editor_ui::FrameContext {
            spawn,
            seconds,
            camera: renderer.camera(),
        };
        let mut focus = false;
        layer.run(window, renderer.gpu(), |ui| {
            let model = editor_ui::Model {
                editor,
                scene: sim,
                sun: &mut sun,
                files,
                data: DataReport {
                    title: "Car data",
                    lines: car_files.statuses(),
                },
            };
            focus |= panels.show(ui, model, frame).focus;
        });
        *renderer.sun_mut() = sun;
        if focus {
            renderer.centre_view(editor.centre(sim));
        }
        car_editor::summary(editor, sim) != before
    }

    /// Only in edit mode.
    fn ui_takes_keys(&self) -> bool {
        self.editing()
    }

    #[cfg(feature = "editor")]
    fn status(&self) -> Option<String> {
        Some(self.editor.status(&self.sim))
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        self.sync_car_type();
        if let Some(renderer) = &mut self.renderer {
            #[cfg(feature = "editor")]
            renderer.set_edit_view(self.editor.active(), self.editor.selected());
            renderer.render(self.sim.view(), ui);
        }
    }

    #[cfg_attr(not(feature = "editor"), expect(unused_variables))]
    fn after_render(&mut self, seconds: f32, cursor: Option<(f64, f64)>) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        if let Some((eye, target)) = renderer.last_view() {
            let frame = FrameInfo {
                seconds,
                editing: self.editing(),
                eye,
                target,
            };
            self.hooks.frame(self.sim.view(), &frame);
        }
        // A grabbed object stays under a still cursor while the camera moves.
        #[cfg(feature = "editor")]
        if let Some(cursor) = cursor {
            self.editor
                .drag_view(&mut self.sim, &renderer.camera(), cursor);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(width, height);
        }
    }

    #[cfg(feature = "editor")]
    fn holds_key(&self, press: KeyPress, input: &Input) -> bool {
        keys::holds(&self.editor, press, input)
    }

    /// The editor's keys (`editor::keys`), then those of the car scene.
    #[cfg(feature = "editor")]
    fn key(&mut self, press: KeyPress, input: &mut Input) -> Option<String> {
        let KeyPress {
            key,
            pressed,
            repeat,
        } = press;
        if !pressed {
            return None;
        }
        // Backspace works outside edit mode too and may need the sedan.
        if self.editor.active() || key == KeyCode::Backspace {
            self.provide_assets();
        }
        let target = keys::Target {
            editor: &mut self.editor,
            scene: &mut self.sim,
            files: &mut self.files,
            sun: self.renderer.as_mut().map(|r| r.sun_mut()),
        };
        let status = match keys::press(target, press, input) {
            // The hooks do not hear of it.
            Pressed::Restarted => return None,
            Pressed::Unused => self.car_key(key, repeat),
            Pressed::Used => self.status(),
            Pressed::Centre(point) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.centre_view(point);
                }
                self.status()
            }
        };
        if !repeat {
            self.hooks.key_pressed(key);
        }
        status
    }

    #[cfg(not(feature = "editor"))]
    fn key(&mut self, press: KeyPress, _input: &mut Input) -> Option<String> {
        if press.pressed {
            self.car_key(press.key, press.repeat);
            if !press.repeat {
                self.hooks.key_pressed(press.key);
            }
        }
        None
    }

    #[cfg(feature = "editor")]
    fn left_button(&mut self, pressed: bool, cursor: Option<(f64, f64)>) -> bool {
        let Some(renderer) = &self.renderer else {
            return false;
        };
        match cursor {
            Some(cursor) if pressed => {
                self.editor
                    .press_view(&self.sim, &renderer.camera(), cursor)
            }
            _ => {
                self.editor.release(cursor);
                false
            }
        }
    }

    /// Moves a grabbed object with the cursor, and turns the camera.
    #[cfg_attr(not(feature = "editor"), expect(unused_variables))]
    fn cursor_moved(&mut self, cursor: (f64, f64), turn: Option<(f32, f32)>) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        #[cfg(feature = "editor")]
        self.editor
            .drag_view(&mut self.sim, &renderer.camera(), cursor);
        if let Some((dx, dy)) = turn {
            renderer.look(dx, dy);
        }
    }

    fn scroll(&mut self, lines: f32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.scroll(lines);
        }
    }

    fn files_changed(&mut self, files: FileSet, ready: ReadyChanges) {
        for (index, car_type) in CarType::all().enumerate() {
            if files.contains(index) {
                self.car_files.reload(car_type, &mut self.sim);
                log_car_reload(&self.car_files, car_type, ready.first_change);
            }
        }
    }

    /// The car model is read at start only, so the shaders are all the scene reloads beside
    /// the car data.
    fn reload_shader(&mut self) -> Result<(), String> {
        match &mut self.renderer {
            Some(renderer) => renderer.reload_shader(),
            None => Ok(()),
        }
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        let sim = &mut self.sim;
        Some(Box::new(CarMeasurements {
            render: self.renderer.as_mut().and_then(|r| r.take_stats()),
            sim: sim.take_profile(),
            car_names: (0..sim.car_count()).map(|i| sim.car_name(i)).collect(),
        }))
    }
}

/// The launch key that a key is, in every mode.
#[cfg(feature = "editor")]
fn launch_key(key: KeyCode) -> Option<LaunchKey> {
    Some(match key {
        KeyCode::Equal | KeyCode::NumpadAdd => LaunchKey::Faster,
        KeyCode::Minus | KeyCode::NumpadSubtract => LaunchKey::Slower,
        KeyCode::KeyT => LaunchKey::Turn,
        _ => return None,
    })
}

fn log_car_event(event: CarEvent) {
    match event {
        CarEvent::Part(kind, PartState::Loose) => {
            log::info("car", format_args!("{} loose", kind.name()))
        }
        CarEvent::Part(kind, _) => log::info("car", format_args!("{} off", kind.name())),
        CarEvent::WheelBent { wheel, toe } => {
            let name = ["front left", "front right", "rear left", "rear right"][wheel];
            log::info(
                "car",
                format_args!("{name} wheel bent, toe {:.1} degrees", toe.to_degrees()),
            );
        }
        CarEvent::EnginePower(share) => {
            log::info(
                "car",
                format_args!("engine damaged, power {:.0} %", share * 100.0),
            );
        }
    }
}

fn log_car_reload(car_files: &CarFiles, car_type: CarType, first_change: Instant) {
    let status = car_files.status(car_type);
    if status.error {
        log::error("car", format_args!("{}", status.text));
    } else {
        log::info(
            "car",
            format_args!(
                "car parameters {} reloaded ({} ms after change detected)",
                car_type.data_file(),
                first_change.elapsed().as_millis()
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::NoHooks;
    use engine::module::hot_reload::WatchedFiles;

    /// A car scene without a window, renderer or files.
    fn app() -> CarApp {
        let mut sim = CarSim::new();
        let car_files = CarFiles::start(None, &mut sim);
        CarApp::new(sim, None, car_files, Box::new(NoHooks), &Folders::default())
    }

    /// What the window does with a press or release the UI did not take.
    fn send(app: &mut CarApp, input: &mut Input, key: KeyCode, pressed: bool) -> Option<String> {
        let press = KeyPress {
            key,
            pressed,
            repeat: false,
        };
        if app.holds_key(press, input) {
            input.set(key, pressed);
        }
        app.key(press, input)
    }

    fn tap(app: &mut CarApp, input: &mut Input, key: KeyCode) -> Option<String> {
        let status = send(app, input, key, true);
        send(app, input, key, false);
        status
    }

    #[test]
    fn either_key_of_a_pair_holds_the_control() {
        let mut input = Input::new(BINDINGS);
        input.set(KeyCode::KeyW, true);
        input.set(KeyCode::ArrowUp, true);
        input.set(KeyCode::KeyW, false);
        input.set(KeyCode::KeyQ, true);
        assert_eq!(
            car_input(&input),
            CarInput {
                throttle: true,
                ..CarInput::default()
            }
        );
        input.set(KeyCode::ArrowUp, false);
        assert_eq!(car_input(&input), CarInput::default());
    }

    #[cfg(feature = "editor")]
    #[test]
    fn e_toggles_edit_mode_and_r_restarts_without_a_status() {
        let mut app = app();
        let mut input = Input::new(BINDINGS);
        assert!(!app.ui_takes_keys());
        let status = tap(&mut app, &mut input, KeyCode::KeyE).expect("a status");
        assert!(status.starts_with("EDIT"), "{status}");
        assert!(app.ui_takes_keys());
        let restarts = app.sim.restarts();
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyR), None);
        assert!(app.sim.restarts() > restarts);
        let status = tap(&mut app, &mut input, KeyCode::KeyE).expect("a status");
        assert!(status.starts_with("RUN"), "{status}");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn keys_without_a_meaning_and_releases_give_no_status() {
        let mut app = app();
        let mut input = Input::new(BINDINGS);
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyW), None);
        // An arrow is an editor command in edit mode only.
        assert_eq!(tap(&mut app, &mut input, KeyCode::ArrowUp), None);
        assert_eq!(send(&mut app, &mut input, KeyCode::KeyE, false), None);
        assert!(!app.ui_takes_keys());
        // The launch keys work in both.
        let status = tap(&mut app, &mut input, KeyCode::Equal).expect("a status");
        assert!(status.contains("launch 10 km/h"), "{status}");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_shortcut_marks_ctrl_and_ctrl_s_is_not_held_in_edit_mode() {
        let mut app = app();
        let mut input = Input::new(BINDINGS);
        tap(&mut app, &mut input, KeyCode::KeyE);
        send(&mut app, &mut input, KeyCode::ControlLeft, true);
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(!FlyInput::held(&input).back);
        assert_eq!(input.ctrl_alone_for(), None);
        send(&mut app, &mut input, KeyCode::KeyS, false);
        send(&mut app, &mut input, KeyCode::ControlLeft, false);
        // Without Ctrl, and in run mode with it, S is held as usual.
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(FlyInput::held(&input).back);
        send(&mut app, &mut input, KeyCode::KeyS, false);
        tap(&mut app, &mut input, KeyCode::KeyE);
        send(&mut app, &mut input, KeyCode::ControlLeft, true);
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(input.down(REVERSE));
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_step_is_paused_in_edit_mode() {
        let mut app = app();
        let mut input = Input::new(BINDINGS);
        let start = app.sim.state_hash();
        app.step(&input);
        let stepped = app.sim.state_hash();
        assert_ne!(stepped, start);
        tap(&mut app, &mut input, KeyCode::KeyE);
        app.step(&input);
        app.scripted_step(1);
        assert_eq!(app.sim.state_hash(), stepped);
    }

    #[cfg(not(feature = "editor"))]
    #[test]
    fn without_the_editor_r_restarts_and_e_does_nothing() {
        let mut app = app();
        let mut input = Input::new(BINDINGS);
        let restarts = app.sim.restarts();
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyE), None);
        assert!(!app.editing() && app.sim.restarts() == restarts);
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyR), None);
        assert_eq!(app.sim.restarts(), restarts + 1);
        assert_eq!(app.status(), None);
    }

    #[test]
    fn the_car_data_files_are_watched_by_type() {
        let list = app().watch_list();
        assert_eq!(list.shaders, ["scene.wgsl", "car.wgsl"]);
        let files = WatchedFiles::new(Path::new("assets"), &list);
        for (index, car_type) in CarType::all().enumerate() {
            let path = Path::new("assets").join(car_type.data_file());
            assert_eq!(files.classify_path(&path).files, FileSet::one(index));
        }
    }

    #[test]
    fn measurements_name_the_cars() {
        let mut report = RunReport {
            measurements: app().take_measurements(),
            ..RunReport::default()
        };
        let measured = CarMeasurements::take(&mut report).expect("of the car scene");
        assert_eq!(measured.car_names.len(), 1);
    }
}
