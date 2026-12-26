//! Window and event loop (slice spec section 3.1): runs a program (`app::App`) with its
//! fixed-step simulation and renderer, polls the asset watcher for hot reload, and records
//! frame times for `--frames <n>`. It knows nothing about what the program shows.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::app::{App, KeyPress, RunReport};
use crate::assets::Folders;
use crate::bmp;
use crate::gpu::{CaptureError, Gpu, RenderOptions};
use crate::hot_reload::{AssetWatcher, ReadyChanges, WatchList};
use crate::input::Input;
use crate::log;
use crate::mouse_capture::MouseCapture;
use crate::orbit_camera::MouseDrag;
use crate::time::Accumulator;
use crate::ui_layer::UiLayer;

/// Touchpad pixels that zoom as much as one wheel notch.
const PIXELS_PER_SCROLL_LINE: f64 = 40.0;
/// `--screenshot` gives up after this long without a drawn frame.
const CAPTURE_STALL: Duration = Duration::from_secs(10);

/// Window creation settings.
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub render: RenderOptions,
    /// Where the program's files are.
    pub folders: Folders,
    /// Render this many frames, then exit (`--frames <n>`).
    pub frame_limit: Option<u32>,
    /// Measure the renderer (`--frames`, `--profile`).
    pub measure: bool,
    /// Save the picture at one tick and exit (`--screenshot`).
    pub screenshot: Option<Screenshot>,
}

/// `--screenshot <path> --at-tick <tick>`. The run then takes exactly one step per drawn
/// frame, with `App::scripted_step`, without input, UI or hot reload.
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

struct Runner {
    config: WindowConfig,
    window: Option<Arc<Window>>,
    app: Box<dyn App>,
    error: Option<String>,
    accumulator: Accumulator,
    last_frame: Option<Instant>,
    /// Wall-clock time between consecutive rendered frames, in milliseconds.
    frame_ms: Vec<f64>,
    frames_rendered: u32,
    /// `None` when hot reload is unavailable (no assets directory, watcher failed).
    watcher: Option<AssetWatcher>,
    /// That of `Folders::content`.
    content_watcher: Option<AssetWatcher>,
    /// The keys held right now.
    input: Input,
    /// Mouse buttons and cursor for turning a camera.
    mouse: MouseDrag,
    /// The mouse while the program has it for itself.
    capture_of_mouse: MouseCapture,
    /// Whether the window has the input.
    focused: bool,
    /// The program's UI, if it has one.
    ui: Option<UiLayer>,
    /// `Some` for a `--screenshot` run.
    capture: Option<Capture>,
}

fn log_shader_reload(result: Result<(), String>, first_change: Instant) {
    match result {
        Ok(()) => log::info(
            "shader",
            format_args!(
                "shader reloaded ({} ms after change detected)",
                first_change.elapsed().as_millis()
            ),
        ),
        Err(err) => log::error(
            "shader",
            format_args!(
                "shader reload failed, keeping the last good shader: {}",
                one_line(&err)
            ),
        ),
    }
}

impl Runner {
    /// Puts the program's status line into the window title.
    fn show_status(&self, status: &str) {
        if let Some(window) = &self.window {
            window.set_title(&format!("{} | {status}", self.config.title));
        }
    }

    /// Reloads what a debounced batch of file changes touched. GPU work happens here,
    /// on the main thread. Each reload logs one line: `info:` with the latency from the
    /// first detected change to the resource being ready, or `error:`.
    fn hot_reload(&mut self, ready: ReadyChanges) {
        if !ready.changes.files.is_empty() {
            self.app.files_changed(ready.changes.files, ready);
        }
        if ready.changes.effects {
            self.app.effects_changed();
        }
        if self.app.gpu_mut().is_none() {
            return;
        }
        if ready.changes.shader {
            log_shader_reload(self.app.reload_shader(), ready.first_change);
        }
        let latency = || ready.first_change.elapsed().as_millis();
        if ready.changes.mesh {
            // A mesh reload also reloads the texture its material references.
            match self.app.reload_mesh() {
                Some(Ok(texture_error)) => {
                    log::info(
                        "assets",
                        format_args!("mesh reloaded ({} ms after change detected)", latency()),
                    );
                    if let Some(err) = texture_error {
                        log::error(
                            "assets",
                            format_args!(
                                "texture reload failed, keeping the last good texture: {}",
                                one_line(&err)
                            ),
                        );
                    }
                }
                Some(Err(err)) => log::error(
                    "assets",
                    format_args!(
                        "mesh reload failed, keeping the last good mesh: {}",
                        one_line(&err)
                    ),
                ),
                None => {}
            }
        } else if ready.changes.texture {
            match self.app.reload_texture() {
                Some(Ok(true)) => log::info(
                    "assets",
                    format_args!("texture reloaded ({} ms after change detected)", latency()),
                ),
                Some(Ok(false)) => log::info(
                    "assets",
                    format_args!("texture change ignored (--no-textures)"),
                ),
                Some(Err(err)) => log::error(
                    "assets",
                    format_args!(
                        "texture reload failed, keeping the last good texture: {}",
                        one_line(&err)
                    ),
                ),
                None => {}
            }
        }
    }

    /// Takes the mouse for the program or gives it back, as the program wants it now.
    fn mind_the_mouse(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        // Whoever measures or takes a picture keeps the mouse.
        let check = self.config.frame_limit.is_some() || self.capture.is_some();
        let wanted = self.focused && !check && self.app.captures_mouse();
        if !self.capture_of_mouse.set(wanted, &**window) {
            return;
        }
        // Drags end, and what was under the cursor is no longer.
        self.mouse = MouseDrag::default();
        if wanted {
            self.app.left_button(false, None, &mut self.input);
            if let Some(ui) = &mut self.ui {
                ui.pointer_gone(window);
            }
        }
    }

    /// The window has moved: a captured mouse goes with it.
    fn hold_the_mouse_here(&self) {
        if let Some(window) = &self.window {
            self.capture_of_mouse.renew(&**window);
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
            if !self.app.try_step(&self.input) {
                self.accumulator.drop_time();
                break;
            }
        }
        self.input.advance(seconds);
        self.app.update(&self.input, seconds);
        self.mind_the_mouse();
        if let (Some(layer), Some(window)) = (&mut self.ui, &self.window)
            && self.app.build_ui(layer, window, seconds)
            && let Some(status) = self.app.status()
        {
            self.show_status(&status);
        }
        if let Some(window) = &self.window
            && let Some(gpu) = self.app.gpu_mut()
        {
            let area = self.ui.as_ref().and_then(UiLayer::free_area);
            gpu.place_stats_overlay(window.scale_factor() as f32, area);
        }
        self.app.render(self.ui.as_mut());
        self.app.after_render(seconds, self.mouse.cursor());
        if self.app.wants_exit() {
            event_loop.exit();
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

    /// A frame of a `--screenshot` run: draws the state, then takes one step, until the
    /// wanted tick is drawn and saved.
    fn capture_frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(wanted), Some(capture)) = (&self.config.screenshot, &mut self.capture) else {
            return;
        };
        if capture.result.is_some() {
            return;
        }
        let ready = self.app.ready();
        let Some(gpu) = self.app.gpu_mut().filter(|_| ready) else {
            capture.result = Some(Err(CaptureError::NothingToDraw));
            event_loop.exit();
            return;
        };
        let last = capture.tick == wanted.tick;
        if last {
            gpu.request_capture();
        }
        let before = gpu.presented();
        self.app.render(None);
        let Some(gpu) = self.app.gpu_mut() else {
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
            self.app.scripted_step(capture.tick);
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

impl ApplicationHandler for Runner {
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
                match self.app.create_renderer(
                    Arc::clone(&window),
                    self.config.render,
                    self.config.folders.assets.clone(),
                    self.config.measure,
                ) {
                    Ok(()) => {
                        if self.capture.is_some() {
                            if let Some(Err(err)) = self.app.gpu_mut().map(Gpu::enable_capture) {
                                self.error = Some(err.to_string());
                                event_loop.exit();
                            }
                        } else if let Some(theme) = self.app.ui_theme()
                            && let Some(gpu) = self.app.gpu_mut()
                        {
                            self.ui = Some(UiLayer::new(&window, gpu, theme));
                        }
                        self.focused = window.has_focus();
                        self.window = Some(window);
                        if let Some(status) = self.app.status() {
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
        let captured = self.capture_of_mouse.held();
        // What egui takes for itself must not reach the program. Releases always do, so that
        // no key or button stays held. Keys are egui's only while the program says so; the
        // pointer can always be.
        let pointer = matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::CursorMoved { .. }
        );
        let consumed = match (&mut self.ui, &self.window) {
            // A captured mouse points at nothing.
            (Some(ui), Some(window)) if !(pointer && captured) => ui.on_event(window, &event),
            _ => false,
        } && (pointer || self.app.ui_takes_keys());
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
                        repeat,
                        ..
                    },
                ..
            } if !consumed => {
                if !self.app.escape(repeat) {
                    event_loop.exit();
                }
                self.mind_the_mouse();
            }
            // The engine's own key, in every mode and even while the UI takes keys.
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::F3),
                        state,
                        repeat,
                        ..
                    },
                ..
            } if self.app.stats_overlay() => {
                if state == ElementState::Pressed
                    && !repeat
                    && let Some(gpu) = self.app.gpu_mut()
                {
                    gpu.toggle_stats_overlay();
                }
            }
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
                let press = KeyPress {
                    key,
                    pressed,
                    repeat,
                };
                // Held keys are tracked in every mode, so that releases count.
                if self.app.holds_key(press, &self.input) {
                    self.input.set(key, pressed);
                }
                if let Some(status) = self.app.key(press, &mut self.input) {
                    self.show_status(&status);
                }
            }
            // winit captures the mouse while a button is down, so a drag goes on, and
            // its release arrives, outside the window too.
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                if pressed && consumed {
                    return;
                }
                self.input.set_button(button, pressed);
                self.app.button(button, pressed);
                match button {
                    _ if captured => {}
                    MouseButton::Left => {
                        let grabbed =
                            self.app
                                .left_button(pressed, self.mouse.cursor(), &mut self.input);
                        self.mouse.set_left(pressed && !grabbed);
                        if let Some(status) = self.app.status() {
                            self.show_status(&status);
                        }
                    }
                    MouseButton::Right => {
                        if let Some(cursor) = self.mouse.set_right(pressed) {
                            self.app.right_click(cursor);
                            if let Some(status) = self.app.status() {
                                self.show_status(&status);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // The movement of a captured one comes from the device.
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. } if captured => {}
            WindowEvent::CursorMoved { position, .. } => {
                // The position is recorded even while a widget is being dragged.
                let moved = self.mouse.cursor_moved(position.x, position.y);
                if consumed {
                    return;
                }
                self.app.cursor_moved((position.x, position.y), moved);
            }
            WindowEvent::MouseWheel { delta, .. } if !consumed => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pixels) => {
                        (pixels.y / PIXELS_PER_SCROLL_LINE) as f32
                    }
                };
                self.app.scroll(lines);
            }
            // Releases may never arrive once another window has the input.
            WindowEvent::Focused(false) => {
                self.focused = false;
                self.input.clear();
                self.mouse = MouseDrag::default();
                self.app.left_button(false, None, &mut self.input);
                if captured {
                    self.app.mouse_lost();
                }
                self.mind_the_mouse();
            }
            WindowEvent::Focused(true) => self.focused = true,
            WindowEvent::Moved(_) => self.hold_the_mouse_here(),
            WindowEvent::Resized(size) => {
                self.app.resize(size.width, size.height);
                self.hold_the_mouse_here();
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && self.capture_of_mouse.held()
        {
            self.app.mouse_moved(x, y);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            self.capture_of_mouse.set(false, &**window);
        }
        self.app.closing();
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let ready = self.watcher.as_mut().and_then(|watcher| watcher.poll(now));
        if let Some(ready) = ready {
            self.hot_reload(ready);
        }
        // Only the effects come from a folder of content of its own.
        let ready = self
            .content_watcher
            .as_mut()
            .and_then(|watcher| watcher.poll(now));
        if ready.is_some_and(|ready| ready.changes.effects) {
            self.app.effects_changed();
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

/// Opens the window and runs the event loop with `app` until it is closed (or the frame
/// limit is reached). Returns what was recorded; the first frame has no predecessor, so
/// `--frames n` yields n - 1 frame times.
pub fn run(config: WindowConfig, app: Box<dyn App>) -> Result<RunReport, String> {
    // Before anything of winit, wgpu or kira runs.
    log::capture_libraries();
    let event_loop = EventLoop::new().map_err(|e| format!("failed to create event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let capture = config.screenshot.is_some().then(|| Capture {
        tick: 0,
        last_drawn: Instant::now(),
        result: None,
    });
    // A `--screenshot` run reloads nothing.
    let watched = config.folders.assets.as_ref().filter(|_| capture.is_none());
    let watcher = match watched {
        Some(dir) => match AssetWatcher::start(dir, &app.watch_list()) {
            Ok(watcher) => Some(watcher),
            Err(err) => {
                log::error("window", format_args!("{err}; running without hot reload"));
                None
            }
        },
        None if capture.is_some() => None,
        None => {
            log::error(
                "window",
                format_args!(
                    "could not find an `assets` directory; nothing will be drawn and hot reload is off"
                ),
            );
            None
        }
    };
    let content = config.folders.content.as_ref();
    // A project may be without an `assets` folder.
    let watched_content = content.filter(|dir| capture.is_none() && dir.is_dir());
    let content_watcher =
        watched_content.and_then(
            |dir| match AssetWatcher::start(dir, &WatchList::default()) {
                Ok(watcher) => Some(watcher),
                Err(err) => {
                    log::error(
                        "window",
                        format_args!("{err}; its effects are not reloaded"),
                    );
                    None
                }
            },
        );
    let input = Input::new(app.bindings());
    let mut runner = Runner {
        config,
        window: None,
        app,
        error: None,
        accumulator: Accumulator::default(),
        last_frame: None,
        frame_ms: Vec::new(),
        frames_rendered: 0,
        watcher,
        content_watcher,
        input,
        mouse: MouseDrag::default(),
        capture_of_mouse: MouseCapture::default(),
        focused: false,
        ui: None,
        capture,
    };
    event_loop
        .run_app(&mut runner)
        .map_err(|e| format!("event loop error: {e}"))?;
    let captured = runner.capture.map(|capture| {
        capture
            .result
            .unwrap_or(Err(CaptureError::Closed))
            .map_err(|err| err.to_string())
    });
    match runner.error.or_else(|| captured.and_then(Result::err)) {
        Some(err) => Err(err),
        None => Ok(RunReport {
            frame_ms: runner.frame_ms,
            measurements: runner.app.take_measurements(),
        }),
    }
}
