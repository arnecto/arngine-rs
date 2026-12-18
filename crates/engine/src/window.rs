//! Window and event loop (slice spec section 3.1): drives the fixed-step simulation
//! and the renderer, polls the asset watcher for hot reload, and records frame times
//! for `--frames <n>`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::assets;
use crate::hot_reload::{AssetWatcher, ReadyChanges};
use crate::renderer::{RenderOptions, Renderer};
use crate::sim::{Accumulator, Simulation};

/// Window creation settings.
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub render: RenderOptions,
    /// Render this many frames, then exit (`--frames <n>`).
    pub frame_limit: Option<u32>,
}

struct App {
    config: WindowConfig,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    error: Option<String>,
    sim: Simulation,
    accumulator: Accumulator,
    last_frame: Option<Instant>,
    /// Wall-clock time between consecutive rendered frames, in milliseconds.
    frame_ms: Vec<f64>,
    frames_rendered: u32,
    assets_dir: Option<PathBuf>,
    /// `None` when hot reload is unavailable (no assets directory, watcher failed).
    watcher: Option<AssetWatcher>,
}

impl App {
    /// Reloads what a debounced batch of file changes touched. GPU work happens here,
    /// on the main thread. Each reload logs one line: `info:` with the latency from the
    /// first detected change to the resource being ready, or `error:`.
    fn hot_reload(&mut self, ready: ReadyChanges) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        if ready.changes.shader {
            match renderer.reload_shader() {
                Ok(()) => eprintln!(
                    "info: shader reloaded ({} ms after change detected)",
                    ready.first_change.elapsed().as_millis()
                ),
                Err(err) => {
                    eprintln!(
                        "error: shader reload failed, keeping the last good shader: {}",
                        one_line(&err)
                    )
                }
            }
        }
        let latency = || ready.first_change.elapsed().as_millis();
        if ready.changes.mesh {
            // A mesh reload also reloads the texture its material references.
            match renderer.reload_mesh() {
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
            match renderer.reload_texture() {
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
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let now = Instant::now();
        let elapsed = self.last_frame.map(|last| now.duration_since(last));
        self.last_frame = Some(now);
        let steps = self
            .accumulator
            .advance(elapsed.map_or(0.0, |d| d.as_secs_f32()));
        for _ in 0..steps {
            self.sim.step();
        }
        renderer.render(&self.sim);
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

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(LogicalSize::new(self.config.width, self.config.height))
            .with_resizable(true);
        match event_loop.create_window(attributes) {
            Ok(window) => {
                let window = Arc::new(window);
                match Renderer::new(
                    Arc::clone(&window),
                    self.config.render,
                    self.sim.entity_count() as usize,
                    self.assets_dir.clone(),
                ) {
                    Ok(renderer) => {
                        self.renderer = Some(renderer);
                        self.window = Some(window);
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
            } => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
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

/// Opens the window and runs the event loop with `sim` until it is closed (or the
/// frame limit is reached). Returns the recorded frame times in milliseconds; the
/// first frame has no predecessor, so `--frames n` yields n - 1 values.
pub fn run(config: WindowConfig, sim: Simulation) -> Result<Vec<f64>, String> {
    let event_loop = EventLoop::new().map_err(|e| format!("failed to create event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let assets_dir = assets::find_assets_dir();
    let watcher = match &assets_dir {
        Some(dir) => match AssetWatcher::start(dir) {
            Ok(watcher) => Some(watcher),
            Err(err) => {
                eprintln!("error: {err}; running without hot reload");
                None
            }
        },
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
        renderer: None,
        error: None,
        sim,
        accumulator: Accumulator::default(),
        last_frame: None,
        frame_ms: Vec::new(),
        frames_rendered: 0,
        assets_dir,
        watcher,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("event loop error: {e}"))?;
    match app.error {
        Some(err) => Err(err),
        None => Ok(app.frame_ms),
    }
}
