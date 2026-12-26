//! The game of a project: `--play` opens it in a window of its own, and the Play button of the
//! editor plays it on the level that is being edited.

use std::path::{Path, PathBuf};

use engine::module::app::App;
use engine::module::game::{EditorGame, in_editor};
use engine::module::log;
use engine::module::scene::SceneApp;
use engine::{Error, Program};
use script::ScriptGame;

use crate::project::{Project, SCRIPTS};

#[cfg(test)]
mod first_person;
#[cfg(test)]
mod goal;
#[cfg(test)]
mod shooter;
#[cfg(test)]
mod tests;

/// The window of a project's game, without its folder of the program's own assets.
fn program(project: &Project) -> Program {
    let program = Program::new(&project.name)
        .levels(project.levels())
        .content(project.assets())
        // A saved script is taken over while the game runs.
        .watch(project.scripts());
    let actions = project.actions.iter();
    actions.fold(program, |program, (name, keys)| {
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        program.action(name, &keys)
    })
}

/// The rules of a project's game.
fn game(project: &Project) -> ScriptGame {
    let game = ScriptGame::open(&project.scripts());
    match &project.start_level {
        Some(level) => game.level(level),
        None => game,
    }
}

/// Whether the scripts in `folder` make a game. Some without `main.luau` are a mistake and not
/// a project without rules.
fn is_game(folder: &Path) -> Result<bool, Error> {
    if folder.join("main.luau").is_file() {
        return Ok(true);
    }
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names = files.map(|file| PathBuf::from(file.file_name()));
    let is_script = |name: PathBuf| name.extension().is_some_and(|e| e == "luau" || e == "lua");
    if !names.any(is_script) {
        return Ok(false);
    }
    // It says which name is wrong.
    ScriptGame::check(folder)
        .map(|()| true)
        .map_err(Error::from)
}

/// Plays the project in the editor.
struct Player {
    /// The folder of the project.
    dir: PathBuf,
    /// Those of the program.
    assets: Option<PathBuf>,
}

impl EditorGame for Player {
    type Game = ScriptGame;

    /// `project.json` is read again, so that changed keys count.
    fn play(&mut self) -> Result<Option<(Program, ScriptGame)>, Error> {
        let project = Project::open(&self.dir).map_err(|error| error.to_string())?;
        if !is_game(&project.scripts())? {
            return Ok(None);
        }
        let mut program = program(&project);
        if let Some(assets) = &self.assets {
            program = program.assets(assets);
        }
        // Without a level of its own: it is played on the one in the editor.
        Ok(Some((program, ScriptGame::open(&project.scripts()))))
    }

    fn saved(&mut self) -> Option<Result<String, Error>> {
        let folder = self.dir.join(SCRIPTS);
        match is_game(&folder) {
            Ok(false) => None,
            Ok(true) => Some(match ScriptGame::check(&folder) {
                Ok(()) => Ok("the saved script loads; Play runs it".to_string()),
                Err(why) => Err(why.into()),
            }),
            Err(why) => Some(Err(why)),
        }
    }
}

/// The editor `app` on the project in `dir`; its Play button plays the project's game if there
/// is one.
pub(crate) fn editor(app: SceneApp, dir: PathBuf, assets: Option<PathBuf>) -> Box<dyn App> {
    let scripts = dir.join(SCRIPTS);
    in_editor(app, Some(&scripts), Player { dir, assets })
}

/// Plays the project until its window is closed, or for so many frames.
pub(crate) fn run(
    project: &Project,
    assets: Option<PathBuf>,
    frames: Option<u32>,
) -> Result<(), String> {
    if project.start_level.is_none() {
        log::warning(
            "project",
            "project.json names no \"start_level\": the game begins on the empty ground",
        );
    }
    let mut program = program(project);
    if let Some(assets) = assets {
        program = program.assets(assets);
    }
    if let Some(frames) = frames {
        program = program.frames(frames);
    }
    program
        .run(game(project))
        .map_err(|error| error.to_string())
}
