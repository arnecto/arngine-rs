//! A game on its stage, step by step. There is no window or renderer here.

use glam::Vec3;

use super::actions::Players;
use super::context::{Setup, Tick};
use super::event::Event;
use super::stage::Stage;
use super::state::{Request, State};
use super::{Error, Game};
use crate::log;
use crate::world::ObjectId;

pub(super) struct Run<G> {
    pub(super) game: G,
    pub(super) stage: Box<dyn Stage>,
    pub(super) state: State,
    /// `Stage::restarts` when the game was last started.
    restarts: u64,
    /// Those of the last step.
    events: Vec<Event>,
    /// Kept to reuse the allocation.
    movers: Vec<(ObjectId, Vec3)>,
}

impl<G: Game> Run<G> {
    /// Loads and starts the game.
    pub(super) fn new(
        mut game: G,
        mut stage: Box<dyn Stage>,
        mut state: State,
    ) -> Result<Self, Error> {
        game.load(&mut Setup {
            stage: &mut *stage,
            state: &mut state,
        })?;
        let mut run = Self {
            game,
            stage,
            state,
            restarts: 0,
            events: Vec::with_capacity(32),
            movers: Vec::new(),
        };
        run.start();
        Ok(run)
    }

    fn start(&mut self) {
        self.restarts = self.stage.restarts();
        self.events.clear();
        self.state.begin();
        self.game.start(&mut Tick {
            stage: &mut *self.stage,
            state: &mut self.state,
        });
    }

    /// One step: the events of the last one and `Game::tick`, then the simulation. A paused
    /// game gets `Game::paused_tick` only.
    pub(super) fn step(&mut self, players: Players) {
        if self.stage.restarts() != self.restarts {
            self.start();
        }
        self.state.players = players;
        let paused = self.state.paused;
        let mut cx = Tick {
            stage: &mut *self.stage,
            state: &mut self.state,
        };
        if paused {
            self.game.paused_tick(&mut cx);
        } else {
            for event in self.events.drain(..) {
                self.game.event(&mut cx, event);
            }
            self.game.tick(&mut cx);
        }
        // A level that was put back begins with the next step, as after `load`.
        if self.change_level() || paused {
            return;
        }
        self.stage.advance();
        self.state.steps += 1;
        self.collect();
    }

    /// Does what the game has asked for the level; whether it is at its beginning now.
    fn change_level(&mut self) -> bool {
        let Some(request) = self.state.request.take() else {
            return false;
        };
        self.state.save.write_or_report();
        match request {
            Request::Restart => self.stage.restart(),
            Request::Level(path) => {
                if let Err(error) = self.stage.load(&path) {
                    log::error("level", format_args!("level {}: {error}", path.display()));
                    return false;
                }
            }
        }
        self.start();
        true
    }

    /// Gathers what the step did.
    fn collect(&mut self) {
        let Self {
            stage,
            state,
            events,
            movers,
            ..
        } = self;
        stage.events(&mut |event| events.push(Event::Module(event)));
        movers.clear();
        stage.movers(&mut |id, position| movers.push((id, position)));
        let zones = &stage.world().passive.zones;
        state.presence.update(zones, movers, events);
        state.timers.finish(state.steps, events);
    }
}
