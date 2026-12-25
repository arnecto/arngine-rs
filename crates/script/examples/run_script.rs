//! Runs a script of your own and shows how it ends:
//! `cargo run --release -p script --example run_script -- <file.luau> [steps]`.
//!
//! Without a window: the script gets `start` and then `tick` 60 times for a second of a small
//! level with walls, 180 steps if no number is given. What it can call is in
//! `shared/trial.rs`; scripts to begin with are in `examples/scripts`.

#[path = "shared/trial.rs"]
mod trial;
#[path = "shared/trial_game.rs"]
mod trial_game;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use trial_game::Trial;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: run_script <file.luau> [steps]";
    let path = PathBuf::from(args.next().ok_or(usage)?);
    let steps: u32 = match args.next() {
        Some(steps) => steps.to_str().ok_or(usage)?.parse()?,
        None => 180,
    };
    let text = std::fs::read(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let name = path.file_name().ok_or(usage)?.to_string_lossy();

    let began = Instant::now();
    let game = Trial::new(&name, &text, |line| println!("script: {line}"))?;
    let mut run = trial::program().headless(game)?;
    let mut done = 0;
    while done < steps && run.game().error.is_none() {
        run.steps(1);
        done += 1;
    }
    let seconds = began.elapsed().as_secs_f32();
    match &run.game().error {
        Some(error) => {
            println!("error: {error}");
            println!(
                "The script stopped at step {done}, after {seconds:.2} s; the engine goes on."
            );
            run.steps(60);
            println!("60 more steps ran without the script.");
            Ok(ExitCode::FAILURE)
        }
        None => {
            println!("The script ran for {steps} steps without an error, in {seconds:.2} s.");
            Ok(ExitCode::SUCCESS)
        }
    }
}
