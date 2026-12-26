//! How a program runs a game.

use std::path::{Path, PathBuf};

use super::actions::{Actions, Players};
use super::headless::Headless;
use super::module::Module;
use super::run::Run;
use super::save::Save;
use super::state::State;
use super::window::GameApp;
use super::{Error, Game};
use crate::app::App;
use crate::assets::{self, Folders};
use crate::audio::Audio;
use crate::effects::BuiltinEffect;
use crate::gpu::RenderOptions;
use crate::hot_reload::FolderWatcher;
use crate::log;
use crate::scene::SceneApp;
use crate::window::{self, Screenshot, WindowConfig};

/// A game's program: its title, the modules it is played on if it has any, its folders and
/// its keys. `run` opens the window and returns when it is closed.
pub struct Program {
    title: String,
    modules: Vec<Box<dyn Module>>,
    assets: Option<PathBuf>,
    content: Option<PathBuf>,
    levels: Option<PathBuf>,
    saves: Option<PathBuf>,
    watched: Option<PathBuf>,
    actions: Actions,
    effects: bool,
    /// Whether F3 shows the statistics overlay.
    stats_overlay: bool,
    /// Those switched off.
    effects_off: Vec<BuiltinEffect>,
    /// For checks: see `frames` and `screenshot`.
    frames: Option<u32>,
    screenshot: Option<(PathBuf, u64)>,
    /// The first thing that was wrong with what the program was told.
    error: Option<String>,
}

impl Program {
    /// A program without a module: the game is played on the engine's own scene, with its
    /// obstacles and zones.
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_string(),
            modules: Vec::new(),
            assets: None,
            content: None,
            levels: None,
            saves: None,
            watched: None,
            actions: Actions::default(),
            effects: true,
            stats_overlay: true,
            effects_off: Vec::new(),
            frames: None,
            screenshot: None,
            error: None,
        }
    }

    /// Adds a module to the scene of the game, for example the cars: it brings its own
    /// kinds of objects and the scene that it begins with. The order of these calls is part
    /// of a run: in another order it is another simulation. Modules that cannot be joined,
    /// such as one that is added twice, are reported by `run`.
    pub fn module(mut self, module: impl Module + 'static) -> Self {
        self.modules.push(Box::new(module));
        self
    }

    /// The folder of the assets. Without this it is the first folder `assets` that is found
    /// from the program's own folder, and then from the current one, upwards.
    pub fn assets(mut self, folder: impl Into<PathBuf>) -> Self {
        self.assets = Some(folder.into());
        self
    }

    /// Another folder of assets for what the levels and the game take from there: models,
    /// sounds and effects. The engine's shaders and a module's data stay in the folder of the
    /// assets. Without this that one is for both.
    pub fn content(mut self, folder: impl Into<PathBuf>) -> Self {
        self.content = Some(folder.into());
        self
    }

    /// The folder of the levels. Without this it is the folder `scenes` beside the assets.
    pub fn levels(mut self, folder: impl Into<PathBuf>) -> Self {
        self.levels = Some(folder.into());
        self
    }

    /// The folder of the levels at `path`, such as `games/mine/levels`, searched upwards
    /// from the program's own folder and then from the current one, as the assets are. So a
    /// program that is copied with its files finds them. `run` reports a folder that is not
    /// found.
    pub fn find_levels(mut self, path: &str) -> Self {
        match assets::find_dir(Path::new(path)) {
            Some(folder) => self.levels = Some(folder),
            None => {
                let missing = format!("no folder `{path}` of levels was found");
                self.error = self.error.or(Some(missing));
            }
        }
        self
    }

    /// The folder of the saved progress. Without this it is a folder with the game's title
    /// in the user's profile (`%APPDATA%\arngine` on Windows, `$XDG_DATA_HOME/arngine` or
    /// `~/.local/share/arngine` elsewhere), and a game without a window keeps its progress
    /// in memory only.
    pub fn saves(mut self, folder: impl Into<PathBuf>) -> Self {
        self.saves = Some(folder.into());
        self
    }

    /// A folder of the game's own files, such as rules or numbers, that is watched with all
    /// its folders while the game runs in a window: `Game::files_changed` tells what was
    /// saved. It may be made later. Assets need none of this.
    pub fn watch(mut self, folder: impl Into<PathBuf>) -> Self {
        self.watched = Some(folder.into());
        self
    }

    /// An action of the game and the keys that hold it: `A` to `Z`, `0` to `9`, `Up`,
    /// `Down`, `Left`, `Right`, `Space`, `Enter`, `Tab`, `Backspace`, `Shift` and `Ctrl`, and
    /// the mouse buttons `MouseLeft`, `MouseRight` and `MouseMiddle`. Letters mean the place on
    /// a US keyboard. An action without keys is for a button of
    /// the game's UI. There can be 32 actions. A mistake here is reported by `run`.
    pub fn action(mut self, name: &str, keys: &[&str]) -> Self {
        let added = self.actions.add(name, keys);
        self.error = self.error.or(added.err());
        self
    }

    /// Switches all effects (sparks, dust, shards). They are on without this; a game can
    /// switch them later, too (`Tick::set_effects`).
    pub fn effects(mut self, on: bool) -> Self {
        self.effects = on;
        self
    }

    /// Switches one of the engine's effects, which are on without this.
    pub fn effect(mut self, effect: BuiltinEffect, on: bool) -> Self {
        self.effects_off.retain(|&off| off != effect);
        if !on {
            self.effects_off.push(effect);
        }
        self
    }

    /// Whether F3 shows the engine's statistics over the picture (frame rate, triangles,
    /// graphics adapter). It does without this; a released game can switch it off.
    pub fn stats_overlay(mut self, on: bool) -> Self {
        self.stats_overlay = on;
        self
    }

    /// For checks: `run` draws this many frames, prints their average time and ends.
    pub fn frames(mut self, count: u32) -> Self {
        self.frames = Some(count);
        self
    }

    /// For checks: `run` saves the picture after `tick` steps as a BMP file and ends. It
    /// takes one step per drawn frame, without input or UI.
    pub fn screenshot(mut self, path: impl Into<PathBuf>, tick: u64) -> Self {
        self.screenshot = Some((path.into(), tick));
        self
    }

    /// Runs the game in a window until the player closes it.
    pub fn run(self, game: impl Game) -> Result<(), Error> {
        let (config, app) = into_app(self, game)?;
        let frames = config.frame_limit;
        let report = window::run(config, app)?;
        if let Some(frames) = frames {
            let total: f64 = report.frame_ms.iter().sum();
            let average = total / report.frame_ms.len().max(1) as f64;
            println!("{frames} frames, {average:.2} ms on average");
        }
        Ok(())
    }

    /// The game without a window. It is loaded and started.
    pub fn headless<G: Game>(self, game: G) -> Result<Headless<G>, Error> {
        let (_, run) = self.open(game, false)?;
        Ok(Headless {
            run,
            players: Players::default(),
        })
    }

    fn folders(&self) -> Folders {
        let mut folders = match &self.assets {
            Some(assets) => Folders::beside(assets.clone()),
            None => Folders::find(),
        };
        folders.content.clone_from(&self.content);
        if self.levels.is_some() {
            folders.scenes.clone_from(&self.levels);
        }
        folders
    }

    fn open<G: Game>(mut self, game: G, heard: bool) -> Result<(Folders, Run<G>), Error> {
        if let Some(error) = self.error.take() {
            return Err(Error::new(error));
        }
        let mut folders = self.folders();
        if !heard {
            // Without a window nothing of the editor is remembered.
            folders.editor_settings = None;
        }
        let modules = std::mem::take(&mut self.modules);
        let modules = modules.into_iter().map(|module| module.open(&folders));
        let mut app = SceneApp::with_modules(&folders, modules.collect::<Result<_, _>>()?)?;
        let state = self.state(&folders, &mut app, heard);
        Ok((folders, Run::new(game, app, state)?))
    }

    /// The rest of the program for a game that is played on the scene in the editor.
    #[cfg(feature = "editor")]
    pub(super) fn state_in(mut self, app: &mut SceneApp, heard: bool) -> Result<State, Error> {
        if let Some(error) = self.error.take() {
            return Err(Error::new(error));
        }
        if !self.modules.is_empty() {
            let why = "a game in the editor is played on the editor's scene and brings no modules";
            return Err(why.into());
        }
        let folders = self.folders();
        Ok(self.state(&folders, app, heard))
    }

    /// What the game begins with, and the switches of the effects in `app`.
    fn state(self, folders: &Folders, app: &mut SceneApp, heard: bool) -> State {
        app.set_effects(self.effects);
        for effect in self.effects_off {
            app.set_effect(effect, false);
        }
        let (save, told) = match self.saves {
            Some(folder) => Save::open(folder),
            None if heard => Save::of_profile(&self.title),
            None => Default::default(),
        };
        if let Some(told) = told {
            match told.strip_prefix("info: ") {
                Some(text) => log::info("save", text),
                None => log::error("save", told.strip_prefix("error: ").unwrap_or(&told)),
            }
        }
        let audio = if heard && folders.assets.is_some() {
            Audio::new()
        } else {
            Audio::silent()
        };
        State::new(self.actions, folders, audio, save)
    }
}

/// The game as a program for `window::run`, for whoever has options of the window to set.
pub fn into_app(program: Program, game: impl Game) -> Result<(WindowConfig, Box<dyn App>), Error> {
    let title = program.title.clone();
    let frame_limit = program.frames;
    let screenshot = program.screenshot.clone();
    let stats_overlay = program.stats_overlay;
    // Before the game reads its files, so that no change falls between. A picture is taken of
    // the game as it is.
    let watched = program.watched.as_ref().filter(|_| screenshot.is_none());
    let watcher = watched.and_then(|folder| {
        let started = FolderWatcher::start(folder);
        let failed = |why: &String| {
            log::error("game", format_args!("{why}; its changes are not noticed"));
        };
        started.inspect_err(failed).ok()
    });
    let (folders, run) = program.open(game, true)?;
    let config = WindowConfig {
        title,
        width: 1280,
        height: 720,
        render: RenderOptions::default(),
        folders,
        frame_limit,
        measure: frame_limit.is_some(),
        screenshot: screenshot.map(|(path, tick)| Screenshot { path, tick }),
    };
    let mut app = GameApp::new(run);
    #[cfg(feature = "editor")]
    app.run.app.set_way_back("F1");
    app.stats_overlay = stats_overlay;
    app.watcher = watcher;
    Ok((config, Box::new(app)))
}
