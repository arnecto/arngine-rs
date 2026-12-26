//! A game on its stage, step by step. There is no window or renderer here.

use std::path::PathBuf;

use glam::Vec3;

use super::actions::Players;
use super::context::{Setup, Tick};
use super::event::Event;
use super::state::{Request, State};
use super::{Error, Game};
use crate::log;
use crate::scene::SceneApp;
use crate::world::ObjectId;

pub(super) struct Run<G> {
    pub(super) game: G,
    pub(super) app: SceneApp,
    pub(super) state: State,
    /// `SceneApp::restarts` when the game was last started.
    restarts: u64,
    /// Those of the last step.
    events: Vec<Event>,
    /// Kept to reuse the allocation.
    movers: Vec<(ObjectId, Vec3)>,
}

impl<G: Game> Run<G> {
    /// Loads and starts the game.
    pub(super) fn new(mut game: G, mut app: SceneApp, mut state: State) -> Result<Self, Error> {
        game.load(&mut Setup {
            app: &mut app,
            state: &mut state,
        })?;
        let mut run = Self {
            game,
            app,
            state,
            restarts: 0,
            events: Vec::with_capacity(32),
            movers: Vec::new(),
        };
        run.start();
        Ok(run)
    }

    /// A game that is not there yet, on a scene that is.
    #[cfg(feature = "editor")]
    pub(super) fn idle(game: G, app: SceneApp, state: State) -> Self {
        Self {
            game,
            restarts: app.restarts(),
            app,
            state,
            events: Vec::new(),
            movers: Vec::new(),
        }
    }

    /// Puts another game in place of the one that there is.
    #[cfg(feature = "editor")]
    pub(super) fn replace(&mut self, game: G, state: State) {
        (self.game, self.state) = (game, state);
        self.events.clear();
    }

    /// Loads and starts the game on the level that there is.
    #[cfg(feature = "editor")]
    pub(super) fn begin(&mut self) -> Result<(), Error> {
        self.game.load(&mut Setup {
            app: &mut self.app,
            state: &mut self.state,
        })?;
        self.start();
        Ok(())
    }

    /// Puts the level back to its beginning, and the game too.
    pub(super) fn restart(&mut self) {
        self.state.save.write_or_report();
        self.app.restart();
        self.start();
    }

    fn start(&mut self) {
        self.restarts = self.app.restarts();
        self.events.clear();
        self.state.begin();
        self.app.scene_mut().read_models();
        self.game.start(&mut Tick {
            app: &mut self.app,
            state: &mut self.state,
        });
    }

    /// Between two steps: files of the game's folder have changed.
    pub(super) fn files_changed(&mut self, files: &[PathBuf]) {
        let mut cx = Tick {
            app: &mut self.app,
            state: &mut self.state,
        };
        self.game.files_changed(&mut cx, files);
    }

    /// One step: the events of the last one and `Game::tick`, then the simulation. A paused
    /// game gets `Game::paused_tick` only.
    pub(super) fn step(&mut self, players: Players) {
        if self.app.restarts() != self.restarts {
            self.start();
        }
        self.state.players = players;
        let paused = self.state.paused;
        let mut cx = Tick {
            app: &mut self.app,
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
        self.app.advance();
        self.state.steps += 1;
        self.collect();
    }

    /// Does what the game has asked for the level; whether it is at its beginning now.
    fn change_level(&mut self) -> bool {
        let Some(request) = self.state.request.take() else {
            return false;
        };
        match request {
            Request::Restart => self.restart(),
            Request::Level(path) => {
                self.state.save.write_or_report();
                if let Err(error) = self.app.load(&path) {
                    log::error("level", format_args!("level {}: {error}", path.display()));
                    return false;
                }
                self.start();
            }
        }
        true
    }

    /// Gathers what the step did.
    fn collect(&mut self) {
        let Self {
            app,
            state,
            events,
            movers,
            ..
        } = self;
        app.events(&mut |event| events.push(Event::Module(event)));
        events.extend(app.impacts().iter().filter_map(|impact| {
            let [first, second] = impact.models;
            Some(Event::Impact {
                object: first.or(second)?,
                other: first.and(second),
                position: impact.at,
                speed: impact.speed,
            })
        }));
        state
            .contacts
            .update(app.scene(), &mut |began, object, other| {
                events.push(if began {
                    Event::ContactBegan { object, other }
                } else {
                    Event::ContactEnded { object, other }
                });
            });
        movers.clear();
        app.movers(&mut |id, position| movers.push((id, position)));
        let zones = &app.world().passive.zones;
        state.presence.update(zones, movers, events);
        state.timers.finish(state.steps, events);
        let done = app.scene().animations_done().iter();
        events.extend(done.map(|&(object, layer)| Event::AnimationDone { object, layer }));
    }
}
