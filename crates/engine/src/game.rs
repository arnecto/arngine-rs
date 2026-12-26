//! The game API, which the root of the crate shows: what a game is written with. It has no
//! type of rapier, wgpu, winit or egui (`boundary.rs` checks it); what a module or a program
//! needs of those is in `module::game`.
//!
//! It is made so that a script could call it later: ids are small numbers that can be
//! copied, names are strings, and everything a game asks for or commands is a method of the
//! context that it is given, with plain values in and out.

use std::fmt;
use std::path::PathBuf;

mod actions;
mod animation;
pub mod calls;
mod camera;
mod context;
mod event;
mod headless;
#[cfg(feature = "editor")]
mod host;
mod module;
mod objects;
mod program;
mod run;
mod save;
mod state;
#[cfg(test)]
mod tests;
mod ui;
mod window;

pub use actions::PlayerId;
pub use animation::{AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, AnimationState};
pub use camera::Camera;
pub use context::{Setup, Tick};
pub use event::{Event, ModuleEvent, TimerId};
pub use headless::Headless;
#[cfg(feature = "editor")]
pub use host::{EditorGame, in_editor};
pub use module::{Context, ContextMut, Module};
pub use objects::{CharacterSpawn, ModelSpawn, RayHit, Velocity};
pub use program::Program;
pub use program::into_app;
pub use save::SaveValue;
pub use ui::{Panel, Place, Ui, raw_ui};

/// A game: its rules, its score, what it shows. `Program` runs it, with a window or without.
///
/// The simulation goes in fixed steps of 1/60 s, and so does the game. In every step the
/// game gets first the events of the step before (`event`), then `tick`; what it commands
/// there is part of the step that follows. The same game with the same input must do the
/// same in every run, so in these methods it asks for no clock and no random numbers from
/// elsewhere, and does nothing in an order that a hash map gives.
pub trait Game: 'static {
    /// Once, before anything runs: the level and the sounds. An error ends the program.
    fn load(&mut self, _cx: &mut Setup) -> Result<(), Error> {
        Ok(())
    }

    /// The level stands at its beginning: after `load`, and again each time it was put back,
    /// also when the editor has changed it. What belongs to one try starts here: the ids of the objects,
    /// which another level has not, the timers, of which none are left, and the score.
    fn start(&mut self, _cx: &mut Tick) {}

    /// Something happened in the step before. One call for each event: first those of the
    /// module in its order, then the impacts of models, then the contacts that ended and
    /// began, then the zones in the order of the level, then the timers, then the clips that
    /// are over.
    fn event(&mut self, _cx: &mut Tick, _event: Event) {}

    /// Once in every step, after its events and before anything moves.
    fn tick(&mut self, _cx: &mut Tick) {}

    /// Instead of `event` and `tick` in every step while the game is paused (`Tick::pause`,
    /// or Esc in a window): nothing moves, the time and the timers stand, and `pressed`
    /// tells which buttons of a menu were clicked.
    fn paused_tick(&mut self, _cx: &mut Tick) {}

    /// Files of the folder that the program watches (`Program::watch`) were saved, added or
    /// removed; also while the game is paused or its level is in the editor. It comes between
    /// two steps, once the files are quiet. The paths are relative to that folder; none at all means that any of its files
    /// may have changed. A run that has to be the same as another watches nothing.
    fn files_changed(&mut self, _cx: &mut Tick, _files: &[PathBuf]) {}

    /// Once in every drawn frame: what the game shows. It can change neither the game nor
    /// the simulation; a button of it is an action, which the next `tick` can ask for.
    fn ui(&self, _cx: &mut Ui) {}

    /// Once in every drawn frame of a paused game, after `ui`: the game's own pause menu.
    /// Returns whether there is one; else the engine shows its menu (resume, restart,
    /// quit).
    fn pause_menu(&self, _cx: &mut Ui) -> bool {
        false
    }
}

/// Why a game cannot go on, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Error {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}
