//! Window and event loop (slice spec section 3.1): drives the fixed-step simulation
//! and the renderer of the car scene or of a `Program` from outside the engine, polls
//! the asset watcher for hot reload, and records frame times for `--frames <n>`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::assets;
use crate::bmp;
use crate::car::{self, CarEvent, CarSim};
use crate::car_model::CarLibrary;
use crate::car_params::CarFiles;
use crate::car_renderer::{self, CarRenderer};
use crate::car_type::CarType;
use crate::editor::{self, Command, Editor};
use crate::editor_settings;
use crate::editor_ui;
use crate::fly_camera::FlyInput;
use crate::gpu::{CaptureError, Gpu, RenderOptions};
use crate::hooks::{CarHooks, FrameInfo};
use crate::hot_reload::{AssetWatcher, ReadyChanges};
use crate::orbit_camera::MouseDrag;
use crate::parts::PartState;
use crate::profile::RunReport;
use crate::scene_file::{self, SceneData, SceneFiles};
use crate::sun::Sun;
use crate::time::Accumulator;
use crate::ui_layer::UiLayer;
use crate::vehicle::CarInput;

/// Touchpad pixels that zoom as much as one wheel notch.
const PIXELS_PER_SCROLL_LINE: f64 = 40.0;
/// Ctrl has to be held this long (s) before it flies the camera down, so that Ctrl+Z,
/// Ctrl+Y and Ctrl+S do not move it.
const CTRL_FLY_DELAY: f32 = 0.35;
/// `--screenshot` gives up after this long without a drawn frame.
const CAPTURE_STALL: Duration = Duration::from_secs(10);

/// Window creation settings.
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub render: RenderOptions,
    /// Render this many frames, then exit (`--frames <n>`).
    pub frame_limit: Option<u32>,
    /// Measure the car renderer (`--frames`, `--profile`).
    pub measure: bool,
    /// Save the picture at one tick and exit (`--screenshot`).
    pub screenshot: Option<Screenshot>,
}

/// `--screenshot <path> --at-tick <tick>`. The run then takes exactly one step per drawn
/// frame, with `car::scripted_input`, without input, UI or hot reload.
pub struct Screenshot {
    pub path: PathBuf,
    pub tick: u64,
}

/// How far a `--screenshot` run is.
struct Capture {
    /// Steps taken.
    tick: u64,
    last_drawn: Instant,
    /// Set once the file is written or cannot be.
    result: Option<Result<(), CaptureError>>,
}

struct App {
    config: WindowConfig,
    window: Option<Arc<Window>>,
    scene: Scene,
    error: Option<String>,
    accumulator: Accumulator,
    last_frame: Option<Instant>,
    /// Wall-clock time between consecutive rendered frames, in milliseconds.
    frame_ms: Vec<f64>,
    frames_rendered: u32,
    assets_dir: Option<PathBuf>,
    /// `None` when hot reload is unavailable (no assets directory, watcher failed).
    watcher: Option<AssetWatcher>,
    /// Driving and camera keys held right now (car scene).
    keys: HeldKeys,
    /// Mouse buttons and cursor for turning the camera (car scene).
    mouse: MouseDrag,
    /// The editor's panels (car scene).
    ui: Option<UiLayer>,
    /// `Some` for a `--screenshot` run.
    capture: Option<Capture>,
}

/// The driving and camera keys, one flag per physical key, so that releasing one of two keys with
/// the same meaning keeps the other in effect.
#[derive(Clone, Copy, Debug, Default)]
struct HeldKeys {
    w: bool,
    up: bool,
    s: bool,
    down: bool,
    a: bool,
    left: bool,
    d: bool,
    right: bool,
    space: bool,
    left_shift: bool,
    right_shift: bool,
    left_ctrl: bool,
    right_ctrl: bool,
    /// How long Ctrl has been down, in seconds.
    ctrl_time: f32,
    /// Ctrl was used for a shortcut; it does not fly until it is released.
    ctrl_chord: bool,
}

impl HeldKeys {
    /// Records a press or release; other keys are ignored.
    fn set(&mut self, key: KeyCode, pressed: bool) {
        let flag = match key {
            KeyCode::KeyW => &mut self.w,
            KeyCode::ArrowUp => &mut self.up,
            KeyCode::KeyS => &mut self.s,
            KeyCode::ArrowDown => &mut self.down,
            KeyCode::KeyA => &mut self.a,
            KeyCode::ArrowLeft => &mut self.left,
            KeyCode::KeyD => &mut self.d,
            KeyCode::ArrowRight => &mut self.right,
            KeyCode::Space => &mut self.space,
            KeyCode::ShiftLeft => &mut self.left_shift,
            KeyCode::ShiftRight => &mut self.right_shift,
            KeyCode::ControlLeft => &mut self.left_ctrl,
            KeyCode::ControlRight => &mut self.right_ctrl,
            _ => return,
        };
        *flag = pressed;
        if !self.ctrl() {
            self.ctrl_time = 0.0;
            self.ctrl_chord = false;
        }
    }

    fn ctrl(self) -> bool {
        self.left_ctrl || self.right_ctrl
    }

    fn shift(self) -> bool {
        self.left_shift || self.right_shift
    }

    /// Counts the time of a frame towards `CTRL_FLY_DELAY`.
    fn advance(&mut self, seconds: f32) {
        if self.ctrl() {
            self.ctrl_time += seconds;
        }
    }

    fn input(self) -> CarInput {
        CarInput {
            throttle: self.w || self.up,
            reverse: self.s || self.down,
            left: self.a || self.left,
            right: self.d || self.right,
            handbrake: self.space,
        }
    }

    /// The free camera's keys. The arrows are editor commands, not flying keys.
    fn fly_input(self) -> FlyInput {
        FlyInput {
            forward: self.w,
            back: self.s,
            left: self.a,
            right: self.d,
            up: self.space,
            down: self.ctrl() && !self.ctrl_chord && self.ctrl_time >= CTRL_FLY_DELAY,
            fast: self.shift(),
        }
    }
}

/// A program of its own that the window runs (`run`): the simulation and renderer of
/// something other than the car scene. It gets no input. Everything but `shader_name`,
/// `create_renderer` and `step` does nothing until the renderer exists.
pub trait Program {
    /// Name of the program's shader file in `assets/shaders/`, watched for hot reload.
    fn shader_name(&self) -> &'static str;
    /// Called once, when the window exists.
    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
    ) -> Result<(), String>;
    /// Runs one fixed step of `time::DT`.
    fn step(&mut self);
    /// Draws one frame.
    fn render(&mut self);
    fn resize(&mut self, width: u32, height: u32);
    /// The renderer's GPU; `None` before there is a renderer.
    fn gpu_mut(&mut self) -> Option<&mut Gpu>;
    /// Whether there is what it takes to draw (`--screenshot` fails otherwise).
    fn ready(&self) -> bool;
    /// Hot reload of the shader; on an error the last good one stays.
    fn reload_shader(&mut self) -> Result<(), String>;
    /// Hot reload of the mesh and its texture. `Ok(Some(..))`: the mesh was reloaded but
    /// the texture failed.
    fn reload_mesh(&mut self) -> Result<Option<String>, String>;
    /// Hot reload of the texture alone; `Ok(false)` when textures are off.
    fn reload_texture(&mut self) -> Result<bool, String>;
}

/// What the window shows. Each renderer is created once the window exists.
enum Scene {
    /// A program from outside the engine.
    Program(Box<dyn Program>),
    /// The car crash prototype (`--car`).
    Car {
        sim: Box<CarSim>,
        renderer: Option<Box<CarRenderer>>,
        editor: Editor,
        /// The file panel; also holds the sun the scene starts with.
        files: Box<SceneFiles>,
        /// The car data files of all types, hot reloaded.
        car_files: Box<CarFiles>,
        /// The models of the car types, for when the editor changes the type.
        library: Box<CarLibrary>,
        /// Code outside the engine that follows the scene (`hooks`).
        hooks: Box<dyn CarHooks>,
        panels: Box<editor_ui::EditorUi>,
    },
}

impl Scene {
    /// Name of this scene's file in `assets/shaders/`.
    fn shader_name(&self) -> &'static str {
        match self {
            Scene::Program(program) => program.shader_name(),
            Scene::Car { .. } => car_renderer::SHADER_FILE,
        }
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        match self {
            Scene::Program(program) => program.create_renderer(window, options, assets_dir)?,
            Scene::Car {
                sim,
                renderer,
                files,
                ..
            } => {
                let start = Instant::now();
                let mut new = CarRenderer::new(window, options, assets_dir, sim)?;
                if measure {
                    new.enable_stats(start.elapsed());
                }
                *new.sun_mut() = files.baseline_sun();
                *renderer = Some(Box::new(new));
            }
        }
        Ok(())
    }

    /// Runs one fixed step; only the car scene uses `input`. The car scene is paused
    /// in edit mode.
    fn step(&mut self, input: CarInput) {
        match self {
            Scene::Program(program) => program.step(),
            Scene::Car { editor, .. } if editor.active() => {}
            Scene::Car { sim, hooks, .. } => {
                sim.step(input);
                hooks.after_step(sim);
                while let Some(hit) = sim.take_hit_report() {
                    let who = match hit.other_car {
                        Some(other) => {
                            format!(
                                "{} against {}, ",
                                sim.car_name(hit.car),
                                sim.car_name(other)
                            )
                        }
                        None => String::new(),
                    };
                    eprintln!(
                        "info: {who}hit at {:.1} m/s, {} zone, crushed {:.2} m over {} steps",
                        hit.speed, hit.zone, hit.depth, hit.steps
                    );
                }
                while let Some(event) = sim.take_event() {
                    log_car_event(event);
                }
            }
        }
    }

    /// Rebuilds the car for the type the layout asks for, if it is another one than the
    /// car's.
    fn sync_car_type(&mut self) {
        let Scene::Car {
            sim,
            car_files,
            library,
            ..
        } = self
        else {
            return;
        };
        if let Some(car_type) = library.sync(sim, car_files) {
            eprintln!("info: car rebuilt as {}", car_type.name());
        }
    }

    /// Gives the car scene the assets of every car type, so that the editor can add, load
    /// and bring back cars. Each model is read once.
    fn provide_assets(&mut self) {
        if let Scene::Car {
            sim,
            car_files,
            library,
            ..
        } = self
        {
            library.provide(sim, CarType::ALL, car_files);
        }
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        match self {
            Scene::Program(program) => program.render(),
            Scene::Car {
                sim,
                renderer: Some(renderer),
                editor,
                ..
            } => {
                renderer.set_edit_view(editor.active(), editor.highlight());
                renderer.render(sim, ui);
            }
            _ => {}
        }
    }

    /// Whether the editor is in edit mode; only then does the UI take the keys.
    fn editing(&self) -> bool {
        matches!(self, Scene::Car { editor, .. } if editor.active())
    }

    /// Builds the panels of this frame. Returns whether the status line changed.
    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        let Scene::Car {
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
        let before = editor.summary(sim);
        // The sun is edited on a copy, because the renderer also lends its device.
        let mut sun = *renderer.sun_mut();
        let spawn = editor_ui::Spawn {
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
                sim,
                sun: &mut sun,
                files,
                car_data: car_files,
            };
            focus |= panels.show(ui, model, frame).focus;
        });
        *renderer.sun_mut() = sun;
        if focus {
            renderer.centre_view(editor.centre(sim));
        }
        editor.summary(sim) != before
    }

    fn resize(&mut self, width: u32, height: u32) {
        match self {
            Scene::Program(program) => program.resize(width, height),
            Scene::Car {
                renderer: Some(renderer),
                ..
            } => renderer.resize(width, height),
            _ => {}
        }
    }

    /// Tells the car scene's hooks about the frame just drawn.
    fn frame_hooks(&mut self, seconds: f32) {
        if let Scene::Car {
            sim,
            renderer: Some(renderer),
            editor,
            hooks,
            ..
        } = self
            && let Some((eye, target)) = renderer.last_view()
        {
            let frame = FrameInfo {
                seconds,
                editing: editor.active(),
                eye,
                target,
            };
            hooks.frame(sim, &frame);
        }
    }

    /// Passes a key press on to the car scene's hooks.
    fn key_hook(&mut self, key: KeyCode) {
        if let Scene::Car { hooks, .. } = self {
            hooks.key_pressed(key);
        }
    }

    /// The car scene's renderer, which holds the cameras, once it exists.
    fn car_renderer_mut(&mut self) -> Option<&mut CarRenderer> {
        match self {
            Scene::Car {
                renderer: Some(renderer),
                ..
            } => Some(renderer),
            _ => None,
        }
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        match self {
            Scene::Program(program) => program.gpu_mut(),
            Scene::Car { renderer, .. } => renderer.as_mut().map(|r| r.gpu_mut()),
        }
    }

    /// Whether the renderer exists and can draw the scene.
    fn ready(&self) -> bool {
        match self {
            Scene::Program(program) => program.ready(),
            Scene::Car { renderer, .. } => renderer.as_ref().is_some_and(|r| r.ready()),
        }
    }

    /// Restarts the car scene (key R); the slice has no reset.
    fn reset(&mut self) {
        if let Scene::Car { sim, editor, .. } = self {
            editor.reset(sim);
        }
    }

    /// Handles a key of the car scene's editor; `shortcut` is what it means with the
    /// modifiers held. Returns the new status line if the key was one.
    fn editor_key(
        &mut self,
        key: KeyCode,
        repeat: bool,
        shortcut: Option<Shortcut>,
    ) -> Option<String> {
        // Backspace works outside edit mode too and may need the sedan.
        if self.editing() || key == KeyCode::Backspace {
            self.provide_assets();
        }
        let Scene::Car {
            sim,
            renderer,
            editor,
            files,
            ..
        } = self
        else {
            return None;
        };
        if let Some(shortcut) = shortcut {
            // Without a renderer (never, once the window exists) there is no sun to keep.
            let renderer = renderer.as_mut()?;
            match shortcut {
                Shortcut::Undo => editor.undo(sim, renderer.sun_mut()),
                Shortcut::Redo => editor.redo(sim, renderer.sun_mut()),
                // Like the panel's Save button, which only edit mode shows.
                Shortcut::Save if editor.active() && !repeat => {
                    files.save(sim, *renderer.sun_mut());
                }
                Shortcut::Save => return None,
            }
            return Some(editor.status(sim));
        }
        match key {
            KeyCode::Delete if !repeat => editor.delete(sim),
            KeyCode::KeyE if !repeat => {
                editor.toggle();
                if editor.active() {
                    eprintln!("info: edit mode; {}", editor::KEYS);
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter if !repeat => {
                editor.start(sim);
                eprintln!("info: {}", editor.status(sim));
            }
            KeyCode::Backspace if !repeat => editor.restore_default(sim),
            // Edit mode leaves Tab to the panels (focus); the driver switches cars in run mode.
            KeyCode::Tab if !repeat && !editor.active() => {
                sim.cycle_driven();
                if sim.car_count() > 1 {
                    eprintln!("info: driving {}", sim.car_name(sim.driven_index()));
                }
            }
            KeyCode::KeyC => {
                if let Some(renderer) = renderer {
                    renderer.centre_view(editor.centre(sim));
                }
            }
            _ => {
                // In run mode the arrows drive; only the launch settings are editor keys.
                let command = edit_command(key).filter(|&c| editor.accepts(c))?;
                editor.command(sim, command);
            }
        }
        Some(editor.status(sim))
    }

    /// The left button in edit mode. Returns whether it grabbed an object, so that it
    /// must not orbit the camera.
    fn left_button(&mut self, pressed: bool, cursor: Option<(f64, f64)>) -> bool {
        let Scene::Car {
            sim,
            renderer: Some(renderer),
            editor,
            ..
        } = self
        else {
            return false;
        };
        match cursor {
            Some(cursor) if pressed => editor.press_view(sim, &renderer.camera(), cursor),
            _ => {
                editor.release(cursor);
                false
            }
        }
    }

    /// Moves a grabbed object with the cursor.
    fn drag(&mut self, cursor: (f64, f64)) {
        if let Scene::Car {
            sim,
            renderer: Some(renderer),
            editor,
            ..
        } = self
        {
            editor.drag_view(sim, &renderer.camera(), cursor);
        }
    }

    /// Moves what the car scene measured into `report`.
    fn report(&mut self, report: &mut RunReport) {
        if let Scene::Car { sim, renderer, .. } = self {
            report.render = renderer.as_mut().and_then(|r| r.take_stats());
            report.sim = sim.take_profile();
            report.car_names = (0..sim.car_count()).map(|i| sim.car_name(i)).collect();
        }
    }

    /// The editor's status line, in the car scene.
    fn status(&self) -> Option<String> {
        match self {
            Scene::Car { sim, editor, .. } => Some(editor.status(sim)),
            Scene::Program(_) => None,
        }
    }
}

/// The editor command of a key.
fn edit_command(key: KeyCode) -> Option<Command> {
    Some(match key {
        KeyCode::ArrowUp => Command::Raise,
        KeyCode::ArrowDown => Command::Lower,
        KeyCode::ArrowLeft => Command::YawLeft,
        KeyCode::ArrowRight => Command::YawRight,
        KeyCode::KeyZ => Command::RollLeft,
        KeyCode::KeyX => Command::RollRight,
        KeyCode::KeyF => Command::PitchUp,
        KeyCode::KeyV => Command::PitchDown,
        KeyCode::Equal | KeyCode::NumpadAdd => Command::Faster,
        KeyCode::Minus | KeyCode::NumpadSubtract => Command::Slower,
        KeyCode::KeyT => Command::TurnLaunch,
        _ => return None,
    })
}

/// A Ctrl shortcut of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Undo,
    Redo,
    Save,
}

/// Ctrl+Z is undo, Ctrl+Y and Ctrl+Shift+Z are redo, Ctrl+S saves the scene file.
fn shortcut(key: KeyCode, ctrl: bool, shift: bool) -> Option<Shortcut> {
    if !ctrl {
        return None;
    }
    match key {
        KeyCode::KeyZ if shift => Some(Shortcut::Redo),
        KeyCode::KeyZ => Some(Shortcut::Undo),
        KeyCode::KeyY => Some(Shortcut::Redo),
        KeyCode::KeyS => Some(Shortcut::Save),
        _ => None,
    }
}

fn log_car_event(event: CarEvent) {
    match event {
        CarEvent::Part(kind, PartState::Loose) => eprintln!("info: {} loose", kind.name()),
        CarEvent::Part(kind, _) => eprintln!("info: {} off", kind.name()),
        CarEvent::WheelBent { wheel, toe } => {
            let name = ["front left", "front right", "rear left", "rear right"][wheel];
            eprintln!(
                "info: {name} wheel bent, toe {:.1} degrees",
                toe.to_degrees()
            );
        }
        CarEvent::EnginePower(share) => {
            eprintln!("info: engine damaged, power {:.0} %", share * 100.0);
        }
    }
}

fn log_car_reload(car_files: &CarFiles, car_type: CarType, first_change: Instant) {
    let status = car_files.status(car_type);
    if status.error {
        eprintln!("error: {}", status.text);
    } else {
        eprintln!(
            "info: car parameters {} reloaded ({} ms after change detected)",
            car_type.data_file(),
            first_change.elapsed().as_millis()
        );
    }
}

fn log_shader_reload(result: Result<(), String>, first_change: Instant) {
    match result {
        Ok(()) => eprintln!(
            "info: shader reloaded ({} ms after change detected)",
            first_change.elapsed().as_millis()
        ),
        Err(err) => eprintln!(
            "error: shader reload failed, keeping the last good shader: {}",
            one_line(&err)
        ),
    }
}

impl App {
    /// Puts the editor's status into the window title (car scene).
    fn show_status(&self, status: &str) {
        if let Some(window) = &self.window {
            window.set_title(&format!("{} | {status}", self.config.title));
        }
    }

    /// Reloads what a debounced batch of file changes touched. GPU work happens here,
    /// on the main thread. Each reload logs one line: `info:` with the latency from the
    /// first detected change to the resource being ready, or `error:`.
    fn hot_reload(&mut self, ready: ReadyChanges) {
        if let Scene::Car { sim, car_files, .. } = &mut self.scene {
            for car_type in CarType::ALL {
                if ready.changes.cars[car_type.index()] {
                    car_files.reload(car_type, sim);
                    log_car_reload(car_files, car_type, ready.first_change);
                }
            }
        }
        let program = match &mut self.scene {
            Scene::Program(program) => program,
            Scene::Car {
                renderer: Some(renderer),
                ..
            } => {
                // The car model is read at start only; the scene has no other mesh or
                // texture files. The car data was handled above.
                if ready.changes.shader {
                    log_shader_reload(renderer.reload_shader(), ready.first_change);
                }
                return;
            }
            _ => return,
        };
        if program.gpu_mut().is_none() {
            return;
        }
        if ready.changes.shader {
            log_shader_reload(program.reload_shader(), ready.first_change);
        }
        let latency = || ready.first_change.elapsed().as_millis();
        if ready.changes.mesh {
            // A mesh reload also reloads the texture its material references.
            match program.reload_mesh() {
                Ok(texture_error) => {
                    eprintln!(
                        "info: mesh reloaded ({} ms after change detected)",
                        latency()
                    );
                    if let Some(err) = texture_error {
                        eprintln!(
                            "error: texture reload failed, keeping the last good texture: {}",
                            one_line(&err)
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "error: mesh reload failed, keeping the last good mesh: {}",
                        one_line(&err)
                    )
                }
            }
        } else if ready.changes.texture {
            match program.reload_texture() {
                Ok(true) => {
                    eprintln!(
                        "info: texture reloaded ({} ms after change detected)",
                        latency()
                    )
                }
                Ok(false) => eprintln!("info: texture change ignored (--no-textures)"),
                Err(err) => {
                    eprintln!(
                        "error: texture reload failed, keeping the last good texture: {}",
                        one_line(&err)
                    )
                }
            }
        }
    }

    /// Advances the simulation by the wall-clock time since the last frame, renders,
    /// and records the frame time. Wall-clock time only feeds the accumulator; the
    /// simulation itself sees only fixed steps.
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            return;
        }
        if self.capture.is_some() {
            self.capture_frame(event_loop);
            return;
        }
        let now = Instant::now();
        let elapsed = self.last_frame.map(|last| now.duration_since(last));
        self.last_frame = Some(now);
        let seconds = elapsed.map_or(0.0, |d| d.as_secs_f32());
        let steps = self.accumulator.advance(seconds);
        for _ in 0..steps {
            self.scene.step(self.keys.input());
        }
        self.keys.advance(seconds);
        if let Some(renderer) = self.scene.car_renderer_mut() {
            renderer.fly(self.keys.fly_input(), seconds);
        }
        if self.scene.editing() {
            self.scene.provide_assets();
        }
        if let (Some(layer), Some(window)) = (&mut self.ui, &self.window)
            && self.scene.build_ui(layer, window, seconds)
            && let Some(status) = self.scene.status()
        {
            self.show_status(&status);
        }
        self.scene.sync_car_type();
        self.scene.render(self.ui.as_mut());
        self.scene.frame_hooks(seconds);
        // A grabbed object stays under a still cursor while the camera moves.
        if let Some(cursor) = self.mouse.cursor() {
            self.scene.drag(cursor);
        }
        self.frames_rendered += 1;
        if let Some(limit) = self.config.frame_limit {
            if let Some(elapsed) = elapsed {
                self.frame_ms.push(elapsed.as_secs_f64() * 1000.0);
            }
            if self.frames_rendered >= limit {
                event_loop.exit();
            }
        }
    }
}

impl App {
    /// A frame of a `--screenshot` run: draws the state, then takes one step, until the
    /// wanted tick is drawn and saved.
    fn capture_frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(wanted), Some(capture)) = (&self.config.screenshot, &mut self.capture) else {
            return;
        };
        if capture.result.is_some() {
            return;
        }
        let ready = self.scene.ready();
        let Some(gpu) = self.scene.gpu_mut().filter(|_| ready) else {
            capture.result = Some(Err(CaptureError::NothingToDraw));
            event_loop.exit();
            return;
        };
        let last = capture.tick == wanted.tick;
        if last {
            gpu.request_capture();
        }
        let before = gpu.presented();
        self.scene.sync_car_type();
        self.scene.render(None);
        let Some(gpu) = self.scene.gpu_mut() else {
            return;
        };
        if gpu.presented() == before {
            // The surface was not available: draw the same state again.
            if capture.last_drawn.elapsed() > CAPTURE_STALL {
                capture.result = Some(Err(CaptureError::Stalled(CAPTURE_STALL)));
                event_loop.exit();
            }
            return;
        }
        capture.last_drawn = Instant::now();
        if !last {
            self.scene.step(car::scripted_input(capture.tick));
            capture.tick += 1;
            return;
        }
        let picture = gpu.take_capture().unwrap_or(Err(CaptureError::NoAnswer));
        capture.result = Some(picture.and_then(|picture| {
            let file = bmp::encode(picture.width, picture.height, &picture.rgb)
                .ok_or(CaptureError::Encode)?;
            std::fs::write(&wanted.path, file)
                .map_err(|err| CaptureError::Write(wanted.path.clone(), err))?;
            println!(
                "screenshot: {} ({} x {}) at tick {}",
                wanted.path.display(),
                picture.width,
                picture.height,
                wanted.tick
            );
            Ok(())
        }));
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attributes = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(LogicalSize::new(self.config.width, self.config.height))
            .with_resizable(true);
        if self.capture.is_some() {
            // The picture's size must not depend on the display scale or on the user.
            attributes = attributes
                .with_inner_size(PhysicalSize::new(self.config.width, self.config.height))
                .with_resizable(false);
        }
        match event_loop.create_window(attributes) {
            Ok(window) => {
                let window = Arc::new(window);
                match self.scene.create_renderer(
                    Arc::clone(&window),
                    self.config.render,
                    self.assets_dir.clone(),
                    self.config.measure,
                ) {
                    Ok(()) => {
                        if self.capture.is_some() {
                            if let Some(Err(err)) = self.scene.gpu_mut().map(Gpu::enable_capture) {
                                self.error = Some(err.to_string());
                                event_loop.exit();
                            }
                        } else if let Some(renderer) = self.scene.car_renderer_mut() {
                            self.ui = Some(UiLayer::new(&window, renderer.gpu()));
                        }
                        self.window = Some(window);
                        if let Some(status) = self.scene.status() {
                            self.show_status(&status);
                        }
                    }
                    Err(err) => {
                        self.error = Some(err);
                        event_loop.exit();
                    }
                }
            }
            Err(err) => {
                self.error = Some(format!("failed to create window: {err}"));
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // What egui takes for itself must not reach the game. Releases always do, so that
        // no key or button stays held. While the scene is played the keys are the game's,
        // and only the pointer can be egui's (over the Stop chip).
        let pointer = matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::CursorMoved { .. }
        );
        let consumed = match (&mut self.ui, &self.window) {
            (Some(ui), Some(window)) => ui.on_event(window, &event),
            _ => false,
        } && (pointer || self.scene.editing());
        // A `--screenshot` run takes no input.
        if self.capture.is_some() && (pointer || matches!(event, WindowEvent::KeyboardInput { .. }))
        {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } if !consumed => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::KeyR),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } if !consumed => self.scene.reset(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(key),
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                if pressed && consumed {
                    return;
                }
                let shortcut =
                    shortcut(key, self.keys.ctrl(), self.keys.shift()).filter(|_| pressed);
                // Held driving keys are tracked in every mode, so that releases count; but
                // the S of Ctrl+S in edit mode must not fly the camera back.
                if !(shortcut == Some(Shortcut::Save) && self.scene.editing()) {
                    self.keys.set(key, pressed);
                }
                if shortcut.is_some() {
                    self.keys.ctrl_chord = true;
                }
                if pressed && let Some(status) = self.scene.editor_key(key, repeat, shortcut) {
                    self.show_status(&status);
                }
                if pressed && !repeat {
                    self.scene.key_hook(key);
                }
            }
            // winit captures the mouse while a button is down, so a drag goes on, and
            // its release arrives, outside the window too.
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                if pressed && consumed {
                    return;
                }
                match button {
                    MouseButton::Left => {
                        let grabbed = self.scene.left_button(pressed, self.mouse.cursor());
                        self.mouse.set_left(pressed && !grabbed);
                        if let Some(status) = self.scene.status() {
                            self.show_status(&status);
                        }
                    }
                    MouseButton::Right => self.mouse.set_right(pressed),
                    _ => {}
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // The position is recorded even while a widget is being dragged.
                let moved = self.mouse.cursor_moved(position.x, position.y);
                if consumed {
                    return;
                }
                self.scene.drag((position.x, position.y));
                if let Some((dx, dy)) = moved
                    && let Some(renderer) = self.scene.car_renderer_mut()
                {
                    renderer.look(dx, dy);
                }
            }
            WindowEvent::MouseWheel { delta, .. } if !consumed => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pixels) => {
                        (pixels.y / PIXELS_PER_SCROLL_LINE) as f32
                    }
                };
                if let Some(renderer) = self.scene.car_renderer_mut() {
                    renderer.scroll(lines);
                }
            }
            // Releases may never arrive once another window has the input.
            WindowEvent::Focused(false) => {
                self.keys = HeldKeys::default();
                self.mouse = MouseDrag::default();
                self.scene.left_button(false, None);
            }
            WindowEvent::Resized(size) => self.scene.resize(size.width, size.height),
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        let ready = self
            .watcher
            .as_mut()
            .and_then(|watcher| watcher.poll(Instant::now()));
        if let Some(ready) = ready {
            self.hot_reload(ready);
        }
        // Continuous rendering; pacing comes from vsync (Fifo) unless `--no-vsync`.
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

/// Collapses a possibly multi-line error into one line, so every failed reload logs
/// exactly one stderr line.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Opens the window and runs the event loop with `program` until it is closed (or the
/// frame limit is reached). Returns what was recorded; the first frame has no
/// predecessor, so `--frames n` yields n - 1 frame times.
pub fn run(config: WindowConfig, program: Box<dyn Program>) -> Result<RunReport, String> {
    run_scene(config, Scene::Program(program))
}

/// Like `run`, for the car scene; R resets it. `scene` is the scene file given at start
/// (`--scene`) and where it came from; `sim` must already be started with it
/// (`SceneData::start`). Its launch setting and sun are taken over here. `car_files` is
/// where `sim` took its car data from. `hooks` follow the scene from outside the engine
/// (`hooks::NoHooks` for none); they are dropped when the window has closed.
pub fn run_car(
    config: WindowConfig,
    sim: CarSim,
    scene: Option<(&Path, &SceneData)>,
    car_files: CarFiles,
    hooks: Box<dyn CarHooks>,
) -> Result<RunReport, String> {
    let editor = Editor::default();
    let sun = scene.map_or_else(Sun::default, |(_, data)| data.sun);
    let files = SceneFiles::new(
        scene_file::scenes_dir(),
        scene.map(|(path, _)| path),
        &sim,
        sun,
    );
    let library = CarLibrary::new(assets::find_assets_dir(), &sim);
    run_scene(
        config,
        Scene::Car {
            sim: Box::new(sim),
            renderer: None,
            editor,
            files: Box::new(files),
            car_files: Box::new(car_files),
            library: Box::new(library),
            hooks,
            panels: Box::new(editor_ui::EditorUi::open(editor_settings::default_path())),
        },
    )
}

fn run_scene(config: WindowConfig, scene: Scene) -> Result<RunReport, String> {
    let event_loop = EventLoop::new().map_err(|e| format!("failed to create event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let assets_dir = assets::find_assets_dir();
    let capture = config.screenshot.is_some().then(|| Capture {
        tick: 0,
        last_drawn: Instant::now(),
        result: None,
    });
    // A `--screenshot` run reloads nothing.
    let watched = assets_dir.as_ref().filter(|_| capture.is_none());
    let watcher = match watched {
        Some(dir) => match AssetWatcher::start(dir, scene.shader_name()) {
            Ok(watcher) => Some(watcher),
            Err(err) => {
                eprintln!("error: {err}; running without hot reload");
                None
            }
        },
        None if capture.is_some() => None,
        None => {
            eprintln!(
                "error: could not find an `assets` directory; nothing will be drawn and hot reload is off"
            );
            None
        }
    };
    let mut app = App {
        config,
        window: None,
        scene,
        error: None,
        accumulator: Accumulator::default(),
        last_frame: None,
        frame_ms: Vec::new(),
        frames_rendered: 0,
        assets_dir,
        watcher,
        keys: HeldKeys::default(),
        mouse: MouseDrag::default(),
        ui: None,
        capture,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("event loop error: {e}"))?;
    let captured = app.capture.map(|capture| {
        capture
            .result
            .unwrap_or(Err(CaptureError::Closed))
            .map_err(|err| err.to_string())
    });
    match app.error.or_else(|| captured.and_then(Result::err)) {
        Some(err) => Err(err),
        None => {
            let mut report = RunReport {
                frame_ms: app.frame_ms,
                ..RunReport::default()
            };
            app.scene.report(&mut report);
            Ok(report)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ctrl_shortcut_does_not_fly_the_camera() {
        let mut keys = HeldKeys::default();
        keys.set(KeyCode::ControlLeft, true);
        keys.advance(0.1);
        assert!(!keys.fly_input().down);
        keys.ctrl_chord = true;
        keys.advance(1.0);
        assert!(!keys.fly_input().down);
        keys.set(KeyCode::ControlLeft, false);
        keys.set(KeyCode::ControlLeft, true);
        keys.advance(CTRL_FLY_DELAY);
        assert!(keys.fly_input().down);
        assert_eq!(shortcut(KeyCode::KeyZ, true, false), Some(Shortcut::Undo));
        assert_eq!(shortcut(KeyCode::KeyZ, true, true), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyY, true, false), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyS, true, false), Some(Shortcut::Save));
        assert_eq!(shortcut(KeyCode::KeyZ, false, false), None);
        assert_eq!(shortcut(KeyCode::KeyS, false, false), None);
    }

    #[test]
    fn either_key_of_a_pair_holds_the_control() {
        let mut keys = HeldKeys::default();
        keys.set(KeyCode::KeyW, true);
        keys.set(KeyCode::ArrowUp, true);
        keys.set(KeyCode::KeyW, false);
        keys.set(KeyCode::KeyQ, true);
        assert_eq!(
            keys.input(),
            CarInput {
                throttle: true,
                ..CarInput::default()
            }
        );
        keys.set(KeyCode::ArrowUp, false);
        assert_eq!(keys.input(), CarInput::default());
    }

    #[test]
    fn flying_keys_leave_the_arrows_to_the_editor() {
        let mut keys = HeldKeys::default();
        for key in [KeyCode::ArrowUp, KeyCode::ArrowLeft] {
            keys.set(key, true);
        }
        assert_eq!(keys.fly_input(), FlyInput::default());
        keys.set(KeyCode::ControlRight, true);
        keys.set(KeyCode::ShiftLeft, true);
        keys.set(KeyCode::ShiftRight, true);
        keys.set(KeyCode::ShiftLeft, false);
        keys.advance(1.0);
        assert_eq!(
            keys.fly_input(),
            FlyInput {
                down: true,
                fast: true,
                ..FlyInput::default()
            }
        );
    }
}
