//! What the engine's window runs (`window::run`): a program with its own simulation,
//! renderer, UI and keys.
//!
//! This is the module-author level of the engine: it may use `wgpu`, `winit` and `egui`
//! types and makes no promise to games. A game is run by the program that `game::window`
//! makes of it and its module, and sees no `wgpu` or `rapier` types.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use winit::window::Window;

use crate::gpu::{Gpu, RenderOptions};
use crate::hot_reload::{FileSet, ReadyChanges, WatchList};
use crate::input::{Binding, Input, KeyCode, MouseButton};
use crate::ui_layer::UiLayer;

/// A press or release of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: KeyCode,
    pub pressed: bool,
    pub repeat: bool,
}

/// What a closed window leaves behind.
#[derive(Debug, Default)]
pub struct RunReport {
    /// Wall-clock time between consecutive rendered frames (`--frames`), in milliseconds.
    pub frame_ms: Vec<f64>,
    /// What the program itself measured (`App::take_measurements`); its own type.
    pub measurements: Option<Box<dyn Any>>,
}

/// A program the window runs. The window owns the event loop, Esc (`escape`) and close, the fixed-step
/// accumulator, the frame limit, `--screenshot`, the UI layer and the held keys and mouse
/// buttons.
///
/// A frame calls `try_step` zero or more times (`step`, for most programs), then `update`, `build_ui`, `render` and
/// `after_render`.
pub trait App {
    /// The actions of `Input` and their keys.
    fn bindings(&self) -> &'static [Binding] {
        &[]
    }

    /// The files watched for hot reload.
    fn watch_list(&self) -> WatchList;

    /// Called once, when the window exists. `measure` asks for the renderer's part of
    /// `take_measurements`.
    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String>;

    /// The renderer's GPU; `None` before there is a renderer.
    fn gpu_mut(&mut self) -> Option<&mut Gpu>;

    /// Whether there is what it takes to draw (`--screenshot` fails otherwise).
    fn ready(&self) -> bool;

    /// Runs one fixed step of `time::DT`.
    fn step(&mut self, input: &Input);

    /// Runs one step, unless the program has to wait, for example for the other player of a
    /// network game. Returns whether it ran. If not, the window forgets the time that is
    /// due, so that no steps are made up for later, and asks again when the next is due.
    fn try_step(&mut self, input: &Input) -> bool {
        self.step(input);
        true
    }

    /// The step number `tick` of a `--screenshot` run, which takes no input.
    fn scripted_step(&mut self, _tick: u64) {
        self.step(&Input::default());
    }

    /// Once per frame, after the steps: what follows wall-clock time, such as a camera.
    fn update(&mut self, _input: &Input, _seconds: f32) {}

    /// For a program with an egui UI, what sets up its look; `None` means there is no UI.
    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        None
    }

    /// Builds the UI of this frame. Returns whether the status line changed.
    fn build_ui(&mut self, _layer: &mut UiLayer, _window: &Window, _seconds: f32) -> bool {
        false
    }

    /// Esc was pressed (and not taken by the UI). Returns whether the program has used it;
    /// else the window closes.
    fn escape(&mut self, _repeat: bool) -> bool {
        false
    }

    /// Whether the program asks for the window to close; looked at after each frame.
    fn wants_exit(&self) -> bool {
        false
    }

    /// The event loop is about to end.
    fn closing(&mut self) {}

    /// Whether F3 shows the engine's statistics overlay. Without it F3 is the program's.
    fn stats_overlay(&self) -> bool {
        true
    }

    /// Whether the UI may take keys. The pointer it takes is always its own.
    fn ui_takes_keys(&self) -> bool {
        false
    }

    /// The status line shown in the window title.
    fn status(&self) -> Option<String> {
        None
    }

    /// Draws one frame, with the UI on top if there is one.
    fn render(&mut self, ui: Option<&mut UiLayer>);

    /// After a frame was drawn; `cursor` is the last known one, in pixels.
    fn after_render(&mut self, _seconds: f32, _cursor: Option<(f64, f64)>) {}

    fn resize(&mut self, width: u32, height: u32);

    /// Whether `Input` records this press or release.
    fn holds_key(&self, _press: KeyPress, _input: &Input) -> bool {
        true
    }

    /// A key that the UI did not take; releases always arrive, except of Escape. Returns
    /// the new status line if it changed.
    fn key(&mut self, _press: KeyPress, _input: &mut Input) -> Option<String> {
        None
    }

    /// A mouse button; a press that the UI took does not arrive, releases always do. The two
    /// methods below, for picking and turning a camera, come besides, unless the mouse is
    /// captured.
    fn button(&mut self, _button: MouseButton, _pressed: bool) {}

    /// Whether the program wants the mouse for itself: the cursor hidden and kept in the
    /// window. The window asks in every frame and after Esc, and gives the mouse back when the
    /// answer is no, when another window has the input and when the program ends. It takes
    /// none for `--frames` and `--screenshot`.
    fn captures_mouse(&self) -> bool {
        false
    }

    /// The captured mouse moved, in its own counts: right and down. It is not told of as
    /// `cursor_moved`.
    fn mouse_moved(&mut self, _x: f64, _y: f64) {}

    /// Another window has the input, and with it the mouse that was captured.
    fn mouse_lost(&mut self) {}

    /// The right button was clicked at `cursor`: pressed and released in one place (a
    /// drag turns the camera).
    fn right_click(&mut self, _cursor: (f64, f64)) {}

    /// The left mouse button; a press the UI took does not arrive, and focus loss is a
    /// release without a cursor. Returns whether the program grabbed something, so that the
    /// drag must not turn a camera.
    fn left_button(
        &mut self,
        _pressed: bool,
        _cursor: Option<(f64, f64)>,
        _input: &mut Input,
    ) -> bool {
        false
    }

    /// The pointer moved. `turn` is the movement if a held button turns the camera.
    fn cursor_moved(&mut self, _cursor: (f64, f64), _turn: Option<(f32, f32)>) {}

    /// The mouse wheel, in lines.
    fn scroll(&mut self, _lines: f32) {}

    /// Some of `watch_list().files` changed. Called whether or not there is a renderer.
    fn files_changed(&mut self, _files: FileSet, _ready: ReadyChanges) {}

    /// An effect file changed. Called whether or not there is a renderer.
    fn effects_changed(&mut self) {}

    /// Hot reload of the shader; on an error the last good one stays.
    fn reload_shader(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Hot reload of the mesh and its texture; `None` if the program reloads no mesh.
    /// `Ok(Some(..))`: the mesh was reloaded but the texture failed.
    fn reload_mesh(&mut self) -> Option<Result<Option<String>, String>> {
        None
    }

    /// Hot reload of the texture alone; `None` if the program reloads none, `Ok(false)`
    /// when textures are off.
    fn reload_texture(&mut self) -> Option<Result<bool, String>> {
        None
    }

    /// What was measured, once the window has closed.
    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        None
    }
}
