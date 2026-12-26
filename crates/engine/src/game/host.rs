//! An editor that plays a game: the Play button begins the program's game on the level that is
//! in the editor, and Stop brings the level back as it was. In between the window is that of a
//! game (`window::GameApp`), with a chip and F1 for Stop.
//!
//! Every Play makes the game and its settings anew, so what was changed of its files counts,
//! and nothing of the try before is left.

use std::path::{Path, PathBuf};

use super::save::Save;
use super::state::State;
use super::window::GameApp;
use super::{Error, Event, Game, Setup, Tick, Ui};
use crate::app::App;
use crate::assets::Folders;
use crate::audio::Audio;
use crate::hot_reload::FolderWatcher;
use crate::log;
use crate::scene::SceneApp;
use crate::{Program, game::run::Run};

/// The game of a program that is an editor (`in_editor`).
pub trait EditorGame: 'static {
    type Game: Game;

    /// Play was asked for: the game, made anew, and its settings. The game is played on the
    /// editor's scene, so it should load no level in `Game::load`, and the program can bring no
    /// modules; its folders are for the levels that the game changes to and for its sounds.
    /// `Program::watch`, `frames` and `screenshot` have no meaning here.
    ///
    /// `None` if there is no game: the level runs without one. An error is shown in the editor,
    /// which stays open.
    fn play(&mut self) -> Result<Option<(Program, Self::Game)>, Error>;

    /// Files of the watched folder were saved while no game was played: what to say about it in
    /// the editor. A game that is played hears of them itself (`Game::files_changed`).
    fn saved(&mut self) -> Option<Result<String, Error>> {
        None
    }
}

/// The program `app`, which is or will be in edit mode, with `game` for its Play button.
/// `watched` is the folder of the game's own files; it may be made later.
pub fn in_editor(app: SceneApp, watched: Option<&Path>, game: impl EditorGame) -> Box<dyn App> {
    let mut app = hosted(app, game, true);
    app.watcher = watched.and_then(|folder| {
        let started = FolderWatcher::start(folder);
        let failed = |why: &String| {
            log::error("game", format_args!("{why}; its changes are not noticed"));
        };
        started.inspect_err(failed).ok()
    });
    Box::new(app)
}

/// `heard`: with sound, and with the saved progress of the user's profile.
pub(super) fn hosted<E: EditorGame>(
    mut app: SceneApp,
    game: E,
    heard: bool,
) -> GameApp<Guest<E::Game>> {
    app.ask_before_playing("F1");
    let mut app = GameApp::new(Run::idle(Guest(None), app, no_state()));
    app.host = Some(Host {
        source: Box::new(game),
        playing: false,
        heard,
        shown: None,
    });
    app
}

fn no_state() -> State {
    State::new(
        Default::default(),
        &Folders::default(),
        Audio::silent(),
        Save::default(),
    )
}

/// The place of a game that is there only while it is played.
pub(super) struct Guest<G>(pub(super) Option<G>);

impl<G: Game> Game for Guest<G> {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        self.0.as_mut().map_or(Ok(()), |game| game.load(cx))
    }

    fn start(&mut self, cx: &mut Tick) {
        if let Some(game) = &mut self.0 {
            game.start(cx);
        }
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        if let Some(game) = &mut self.0 {
            game.event(cx, event);
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if let Some(game) = &mut self.0 {
            game.tick(cx);
        }
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        if let Some(game) = &mut self.0 {
            game.paused_tick(cx);
        }
    }

    fn files_changed(&mut self, cx: &mut Tick, files: &[PathBuf]) {
        if let Some(game) = &mut self.0 {
            game.files_changed(cx, files);
        }
    }

    fn ui(&self, cx: &mut Ui) {
        if let Some(game) = &self.0 {
            game.ui(cx);
        }
    }

    fn pause_menu(&self, cx: &mut Ui) -> bool {
        self.0.as_ref().is_some_and(|game| game.pause_menu(cx))
    }
}

/// `EditorGame` for the place `G` that its game takes.
pub(super) trait Source<G> {
    fn play(&mut self) -> Result<Option<(Program, G)>, Error>;

    fn saved(&mut self) -> Option<Result<String, Error>>;

    /// The place without a game.
    fn nobody(&self) -> G;
}

impl<E: EditorGame> Source<Guest<E::Game>> for E {
    fn play(&mut self) -> Result<Option<(Program, Guest<E::Game>)>, Error> {
        let found = EditorGame::play(self)?;
        Ok(found.map(|(program, game)| (program, Guest(Some(game)))))
    }

    fn saved(&mut self) -> Option<Result<String, Error>> {
        EditorGame::saved(self)
    }

    fn nobody(&self) -> Guest<E::Game> {
        Guest(None)
    }
}

/// What a `GameApp` in an editor has more than another.
pub(super) struct Host<G> {
    pub(super) source: Box<dyn Source<G>>,
    /// The game has the window; else the editor, or the level that runs without a game.
    pub(super) playing: bool,
    heard: bool,
    /// Whether a game was played and whether edit mode was on, when the title was last made.
    shown: Option<(bool, bool)>,
}

impl<G: Game> GameApp<G> {
    /// F1: Play or Stop, done by the next `play_or_stop`.
    pub(super) fn switch(&mut self) {
        if self.playing() {
            self.run.state.quit = true;
        } else {
            self.run.app.ask_to_play();
        }
    }

    /// Whether the title has to be made anew.
    pub(super) fn mode_changed(&mut self) -> bool {
        let editing = self.run.app.editing();
        let Some(host) = &mut self.host else {
            return false;
        };
        let now = Some((host.playing, editing));
        std::mem::replace(&mut host.shown, now) != now
    }

    /// Once in every frame, between the steps and the picture: begins or ends the game if that
    /// was asked for.
    pub(super) fn play_or_stop(&mut self) {
        let Some(host) = &mut self.host else {
            return;
        };
        if host.playing {
            if self.run.state.quit {
                self.stop();
            }
            return;
        }
        let Some(leaving) = self.run.app.take_leaving() else {
            return;
        };
        let begun = match host.source.play() {
            Ok(Some((program, game))) => {
                let state = program.state_in(&mut self.run.app, host.heard);
                state.map(|state| (game, state))
            }
            Ok(None) => return self.run.app.leave_editing(leaving),
            Err(why) => Err(why),
        };
        let (game, state) = match begun {
            Ok(begun) => begun,
            Err(why) => return self.run.app.fail(format!("cannot play: {why}")),
        };
        host.playing = true;
        self.forget_input();
        self.run.app.begin_play();
        log::info("editor", "playing; F1 or the Stop button comes back");
        self.run.replace(game, state);
        if let Err(why) = self.run.begin() {
            self.stop();
            self.run.app.fail(format!("cannot play: {why}"));
        }
    }

    fn stop(&mut self) {
        let Some(host) = &mut self.host else {
            return;
        };
        host.playing = false;
        // What the game has not saved is written when its state goes.
        self.run.replace(host.source.nobody(), no_state());
        self.forget_input();
        self.run.app.end_play();
        log::info("editor", "stopped; the level is as it was before Play");
    }
}
