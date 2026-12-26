//! A game without a window, for tests and for whoever computes a run.

use std::path::PathBuf;

use super::Game;
use super::actions::{Held, PlayerId, Players};
use super::camera::Camera;
use super::run::Run;
use crate::screen_look::ScreenEffect;

/// A game that runs without a window, picture or sound, as fast as it is told to
/// (`Program::headless`). The same input gives the same run as in a window.
pub struct Headless<G> {
    pub(super) run: Run<G>,
    pub(super) players: Players,
}

impl<G: Game> Headless<G> {
    /// Lets a player hold an action, or let go of it, from the next step on. Returns whether
    /// there are such a player and such an action.
    pub fn hold(&mut self, player: PlayerId, action: &str, down: bool) -> bool {
        let bit = self.run.state.actions.bit(action);
        let Some(held) = self.players.get_mut(player.index()).filter(|_| bit != 0) else {
            return false;
        };
        if !down {
            held.down &= !bit;
        } else if held.down & bit == 0 {
            held.down |= bit;
            held.pressed |= bit;
        }
        true
    }

    /// Turns a player's view with the mouse in the next step: so many degrees to the right and
    /// up, rounded to what a mouse can tell (0.05). `Tick::look` gives them, whether or not the
    /// game has captured the mouse. Returns whether there is such a player.
    pub fn look(&mut self, player: PlayerId, right: f32, up: f32) -> bool {
        let held = self.players.get_mut(player.index());
        held.map(|held| held.look = Held::counts(right, up))
            .is_some()
    }

    /// Runs `count` steps of 1/60 s.
    pub fn steps(&mut self, count: u32) {
        for _ in 0..count {
            self.run.step(self.players);
            for held in &mut self.players {
                held.pressed = 0;
                held.look = [0; 2];
            }
        }
    }

    /// Tells the game that files have changed (`Game::files_changed`), as a window does.
    /// Without a window nothing is watched.
    pub fn files_changed(&mut self, files: &[PathBuf]) {
        self.run.files_changed(files);
    }

    /// Whether the game is paused.
    pub fn paused(&self) -> bool {
        self.run.state.paused
    }

    /// Whether the game has taken the mouse (`Tick::capture_mouse`).
    pub fn mouse_captured(&self) -> bool {
        self.run.state.captures_mouse
    }

    /// Where the game has put the camera (`Tick::set_camera`), if it has.
    pub fn camera(&self) -> Option<Camera> {
        self.run.state.camera
    }

    /// How strong a screen effect is (`Tick::set_screen_effect`); 0 is off.
    pub fn screen_effect(&self, effect: ScreenEffect) -> f32 {
        self.run.state.look.strength(effect)
    }

    /// Whether the game has asked for the program to end.
    pub fn quit_requested(&self) -> bool {
        self.run.state.quit
    }

    pub fn game(&self) -> &G {
        &self.run.game
    }

    /// The hash of the simulation's state, to compare two runs. What the game itself keeps
    /// is not in it.
    pub fn state_hash(&self) -> u64 {
        self.run.app.state_hash()
    }
}
