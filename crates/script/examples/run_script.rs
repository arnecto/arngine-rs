//! Runs a script of your own without a window and shows how it ends:
//! `cargo run --release -p script --example run_script -- <file.luau> [steps]`.
//!
//! The script is the game of a small level with walls, that of the engine's example `gate`,
//! for 180 steps (3 seconds) if no number is given. What it can call is in
//! `docs/SCRIPT_API.md`; scripts to begin with are in `examples/scripts`. To play a project
//! with a window: `arngine --play <folder>`.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use engine::Program;
use script::ScriptGame;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: run_script <file.luau> [steps]";
    let path = PathBuf::from(args.next().ok_or(usage)?);
    let steps: u32 = match args.next() {
        Some(steps) => steps.to_str().ok_or(usage)?.parse()?,
        None => 180,
    };
    let text =
        std::fs::read_to_string(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let name = path.file_name().ok_or(usage)?.to_string_lossy();
    let levels = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/examples/levels");

    let began = Instant::now();
    let game = ScriptGame::with_text(&name, &text).level("gate");
    // An error is in the log, as in a window.
    let mut run = Program::new("run_script").levels(levels).headless(game)?;
    let mut done = 0;
    while done < steps && run.game().stopped().is_none() {
        run.steps(1);
        done += 1;
    }
    let seconds = began.elapsed().as_secs_f32();
    if run.game().stopped().is_none() {
        println!("The script ran for {steps} steps without an error, in {seconds:.2} s.");
        return Ok(ExitCode::SUCCESS);
    }
    println!("The script stopped at step {done}, after {seconds:.2} s; the engine goes on.");
    run.steps(60);
    println!("60 more steps ran without the script.");
    Ok(ExitCode::FAILURE)
}
