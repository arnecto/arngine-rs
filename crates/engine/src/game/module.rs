//! What a module does so that games can be played on it, and how it adds methods of its own
//! to the contexts of a game. For authors of modules: here are types that games do not see.

use crate::assets::Folders;
use crate::scene::{SceneApp, SceneModule};

/// A module as a game names it for `Program::module`.
pub trait Module {
    /// Makes the module of the engine's scene that the game is played on, with its data from
    /// `folders`; the scene begins with what the module says. Data that cannot be used is reported, and the module's
    /// own is used, if it has some; an error ends the program. (Players who share a run must
    /// have the same data: a module that has fallen back must not take part in one.)
    fn open(self: Box<Self>, folders: &Folders) -> Result<Box<dyn SceneModule>, String>;
}

/// What a game is given to read with. A module implements a trait with its own queries for
/// every `Context`, and one with its commands for `Setup` or `Tick`, which the game imports.
/// `scene::module` and `scene::module_mut` find the module behind a context:
///
/// ```ignore
/// pub trait ToyCommands {
///     fn wind_up(&mut self, toy: ObjectId, turns: f32);
/// }
///
/// impl ToyCommands for Tick<'_> {
///     fn wind_up(&mut self, toy: ObjectId, turns: f32) {
///         if let Some((toys, _)) = module_mut::<ToyModule>(self) {
///             toys.wind_up(toy, turns);
///         }
///     }
/// }
/// ```
pub trait Context {
    /// The program of the scene that the game is played on.
    fn app(&self) -> &SceneApp;
}

/// A context that can also change the simulation.
pub trait ContextMut: Context {
    fn app_mut(&mut self) -> &mut SceneApp;
}
