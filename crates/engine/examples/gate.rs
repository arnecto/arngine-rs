//! The game of `shared/gate_game.rs` in a window: `cargo run --release --example gate`.
//!
//! `--frames <n>` draws n frames and ends; `--shot <file.bmp> <tick>` saves the picture
//! after that many steps and ends, without input or UI.

#[path = "shared/gate_game.rs"]
mod gate_game;

use std::error::Error;
use std::path::PathBuf;

use engine::module::game::into_app;
use engine::module::window::{self, Screenshot};
use gate_game::Gate;

fn main() -> Result<(), Box<dyn Error>> {
    let (mut config, app) = into_app(gate_game::program(), Gate::on("gate"))?;
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        let mut value = || args.next().ok_or(format!("{option} needs more"));
        match option.as_str() {
            "--frames" => {
                config.frame_limit = Some(value()?.parse()?);
                config.measure = true;
            }
            "--shot" => {
                let path = PathBuf::from(value()?);
                let tick = value()?.parse()?;
                config.screenshot = Some(Screenshot { path, tick });
            }
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    let limit = config.frame_limit;
    let report = window::run(config, app)?;
    if let Some(frames) = limit {
        let total: f64 = report.frame_ms.iter().sum();
        let average = total / report.frame_ms.len().max(1) as f64;
        println!("{frames} frames, {average:.2} ms on average");
    }
    Ok(())
}
