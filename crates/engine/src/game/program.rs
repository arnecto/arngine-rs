//! How a program runs a game.

use std::path::PathBuf;

use super::actions::{Actions, Players};
use super::headless::Headless;
use super::run::Run;
use super::save::Save;
use super::stage::{Module, Opened, Stage};
use super::state::{Presence, State, Timers};
use super::window::GameApp;
use super::{Error, Game};
use crate::app::App;
use crate::assets::Folders;
use crate::audio::{Audio, SOUNDS_DIR};
use crate::gpu::RenderOptions;
use crate::log;
use crate::scene::SceneApp;
use crate::window::{self, WindowConfig};

/// A game's program: its title, the module it is played on if it has one, its folders and
/// its keys. `run` opens the window and returns when it is closed.
pub struct Program {
    title: String,
    module: Option<Box<dyn Module>>,
    assets: Option<PathBuf>,
    levels: Option<PathBuf>,
    saves: Option<PathBuf>,
    actions: Actions,
    /// The first thing that was wrong with what the program was told.
    error: Option<String>,
}

impl Program {
    /// A program without a module: the game is played on the engine's own scene, with its
    /// obstacles and zones.
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_string(),
            module: None,
            assets: None,
            levels: None,
            saves: None,
            actions: Actions::default(),
            error: None,
        }
    }

    /// Puts the game on a module, which brings its own scene, for example that of the
    /// cars. There can be one; a second is reported by `run`.
    pub fn module(mut self, module: impl Module + 'static) -> Self {
        if self.module.replace(Box::new(module)).is_some() {
            let second = "a program can have one module only".to_string();
            self.error = self.error.or(Some(second));
        }
        self
    }

    /// The folder of the assets. Without this it is the first folder `assets` that is found
    /// from the program's own folder, and then from the current one, upwards.
    pub fn assets(mut self, folder: impl Into<PathBuf>) -> Self {
        self.assets = Some(folder.into());
        self
    }

    /// The folder of the levels. Without this it is the folder `scenes` beside the assets.
    pub fn levels(mut self, folder: impl Into<PathBuf>) -> Self {
        self.levels = Some(folder.into());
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

    /// An action of the game and the keys that hold it: `A` to `Z`, `0` to `9`, `Up`,
    /// `Down`, `Left`, `Right`, `Space`, `Enter`, `Tab`, `Backspace`, `Shift` and `Ctrl`.
    /// Letters mean the place on a US keyboard. An action without keys is for a button of
    /// the game's UI. There can be 32 actions. A mistake here is reported by `run`.
    pub fn action(mut self, name: &str, keys: &[&str]) -> Self {
        let added = self.actions.add(name, keys);
        self.error = self.error.or(added.err());
        self
    }

    /// Runs the game in a window until the player closes it.
    pub fn run(self, game: impl Game) -> Result<(), Error> {
        let (config, app) = into_app(self, game)?;
        window::run(config, app)?;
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

    fn open<G: Game>(self, game: G, heard: bool) -> Result<(Folders, Run<G>), Error> {
        if let Some(error) = self.error {
            return Err(Error::new(error));
        }
        let mut folders = match self.assets {
            Some(assets) => Folders::beside(assets),
            None => Folders::find(),
        };
        if self.levels.is_some() {
            folders.scenes = self.levels;
        }
        if !heard {
            // Without a window nothing of the editor is remembered.
            folders.editor_settings = None;
        }
        let stage: Box<dyn Stage> = match self.module {
            Some(module) => match module.open(&folders)? {
                Opened::Stage(stage) => stage,
                Opened::Scene(module) => Box::new(SceneApp::with_modules(&folders, vec![module])?),
            },
            None => Box::new(SceneApp::new(&folders)),
        };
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
        let state = State {
            actions: self.actions,
            players: Players::default(),
            steps: 0,
            timers: Timers::default(),
            presence: Presence::default(),
            followed: None,
            audio: if heard && folders.assets.is_some() {
                Audio::new()
            } else {
                Audio::silent()
            },
            levels: folders.scenes.clone(),
            sounds: folders.assets.as_ref().map(|dir| dir.join(SOUNDS_DIR)),
            paused: false,
            quit: false,
            request: None,
            save,
        };
        Ok((folders, Run::new(game, stage, state)?))
    }
}

/// The game as a program for `window::run`, for whoever has options of the window to set.
pub fn into_app(program: Program, game: impl Game) -> Result<(WindowConfig, Box<dyn App>), Error> {
    let title = program.title.clone();
    let (folders, run) = program.open(game, true)?;
    let config = WindowConfig {
        title,
        width: 1280,
        height: 720,
        render: RenderOptions::default(),
        folders,
        frame_limit: None,
        measure: false,
        screenshot: None,
    };
    Ok((config, Box::new(GameApp::new(run))))
}
