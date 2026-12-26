//! `--play`: the game of a project.

use std::path::PathBuf;

use engine::Program;
use engine::module::log;
use script::ScriptGame;

use crate::project::Project;

#[cfg(test)]
mod goal;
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
