//! What a module does so that games can be played on it, and how it adds methods of its own
//! to the contexts of a game. For authors of modules: here are types that games do not see.

use std::any::Any;
use std::path::Path;

use glam::Vec3;

use super::event::ModuleEvent;
use crate::app::App;
use crate::assets::Folders;
use crate::base::Pose;
use crate::gpu::Gpu;
use crate::scene::SceneModule;
use crate::world::{ObjectId, World};

/// A module as a game names it for `Program::module`.
pub trait Module {
    /// Makes what the game is played on, with the module's data from `folders` and the scene
    /// that the module begins with. Data that cannot be used is reported, and the module's
    /// own is used, if it has some; an error ends the program. (Players who share a run must
    /// have the same data: a module that has fallen back must not take part in one.)
    fn open(self: Box<Self>, folders: &Folders) -> Result<Opened, String>;
}

/// What a module gives to play a game on.
pub enum Opened {
    /// A program of its own.
    Stage(Box<dyn Stage>),
    /// A module of the engine's scene.
    Scene(Box<dyn SceneModule>),
}

/// A module's scene with a game on it: the program that shows, edits and reloads it (`App`),
/// here run by the steps of a game. Without a window only the methods of this trait are
/// called; nothing in them may need a renderer.
///
/// While the scene is edited (`editing`) there are no steps.
pub trait Stage: App + Any {
    /// Puts the level in the file in place of what there is, as it is at its beginning. On
    /// an error nothing has changed.
    fn load(&mut self, path: &Path) -> Result<(), String>;

    /// Puts the level back as `load` left it, with what was added since, and drops what has
    /// been commanded. It runs like a fresh load.
    fn restart(&mut self);

    fn world(&self) -> &World;

    /// The object that the editor lists under `name`.
    fn object(&self, name: &str) -> Option<ObjectId>;

    /// Where an object is now.
    fn pose(&self, id: ObjectId) -> Option<Pose>;

    /// Gives `each` the objects that move, which are those that zones notice, in an order
    /// that is the same in every run, with the middle of each.
    fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3));

    /// Moves an object of the level there at once, in the running scene alone: a restart
    /// puts it back. The object becomes one of the `movers`. Returns whether it did: not
    /// for an object that cannot be moved, nor to a place that is none. A module that does
    /// not say otherwise moves nothing.
    fn put(&mut self, _id: ObjectId, _pose: Pose) -> bool {
        false
    }

    /// Runs one fixed step with what the game has commanded since the last one.
    fn advance(&mut self);

    /// Gives `each` what happened in the last step, in its order.
    fn events(&self, each: &mut dyn FnMut(ModuleEvent));

    /// Changes each time the scene is put back to the beginning of its level or gets
    /// another one, so that the game can start anew.
    fn restarts(&self) -> u64;

    /// Whether the scene is being edited.
    fn editing(&self) -> bool {
        false
    }

    /// What the camera follows from the next frame on; `None` is the module's own choice.
    fn follow(&mut self, id: Option<ObjectId>);

    /// Eye and target of the last drawn frame.
    fn view(&self) -> Option<(Vec3, Vec3)>;

    /// `App::gpu_mut` to read only: the game's UI is built while the stage is read.
    fn gpu(&self) -> Option<&Gpu>;

    /// The hash of the simulation's state.
    fn state_hash(&self) -> u64;
}

/// What a game is given to read with. A module implements a trait with its own queries for
/// every `Context`, and one with its commands for `Setup` or `Tick`, which the game imports:
///
/// ```ignore
/// pub trait ToyCommands {
///     fn wind_up(&mut self, toy: ObjectId, turns: f32);
/// }
///
/// impl ToyCommands for Tick<'_> {
///     fn wind_up(&mut self, toy: ObjectId, turns: f32) {
///         if let Some(toys) = stage_mut::<ToyStage>(self) {
///             toys.wind_up(toy, turns);
///         }
///     }
/// }
/// ```
pub trait Context {
    fn stage(&self) -> &dyn Stage;
}

/// A context that can also change the simulation.
pub trait ContextMut: Context {
    fn stage_mut(&mut self) -> &mut dyn Stage;
}

/// The stage behind a context, if it is an `S`: the game runs on that module.
pub fn stage<S: Stage>(context: &impl Context) -> Option<&S> {
    let stage: &dyn Any = context.stage();
    stage.downcast_ref()
}

/// `stage`, to change it.
pub fn stage_mut<S: Stage>(context: &mut impl ContextMut) -> Option<&mut S> {
    let stage: &mut dyn Any = context.stage_mut();
    stage.downcast_mut()
}
