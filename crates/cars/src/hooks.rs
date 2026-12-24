//! The car scene's extension point for code outside the engine (the game layer, later
//! scripts): it is told about every simulation step and every frame, and gets the key
//! presses that the editor's panels leave alone. The engine does not know what is done
//! with them; sounds, for example, are chosen on the other side (see `audio`).

use glam::Vec3;

use crate::car::CarsView;

pub use winit::keyboard::KeyCode;

/// What a frame looked like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    /// Wall-clock time since the previous frame, in seconds.
    pub seconds: f32,
    /// Edit mode: the simulation is paused.
    pub editing: bool,
    /// The camera of this frame: where it is and the point it looks at.
    pub eye: Vec3,
    pub target: Vec3,
}

/// Called by the car module (`car_module`). Every method has an empty default.
pub trait CarHooks {
    /// After each simulation step (there are none in edit mode). `sim.step_events()` holds
    /// what happened to every car in it and `sim.drive_status()` the driven car's state
    /// after it.
    fn after_step(&mut self, _sim: CarsView) {}

    /// Once per drawn frame, after drawing.
    fn frame(&mut self, _sim: CarsView, _frame: &FrameInfo) {}

    /// A key that was pressed (not a repeat) and that the editor's panels did not take. The
    /// engine may have used it too.
    fn key_pressed(&mut self, _key: KeyCode) {}
}

/// Hooks that do nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHooks;

impl CarHooks for NoHooks {}
