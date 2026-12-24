//! `cargo run --release -p wreck-minute`.
//!
//! For checks: `--frames <n>` draws n frames and ends, `--shot <file.bmp> <tick>` saves the
//! picture after that many steps and ends (without input or UI), `--demo` lets the game
//! drive by itself.

use std::error::Error;
use std::path::PathBuf;

// The game API has no limit of frames or screenshot, so these two options use the level of
// the engine for programs, as `examples/gate.rs` does. The game itself does not.
use engine::module::game::into_app;
use engine::module::window::{self, Screenshot};
use wreck_minute::WreckMinute;

fn main() -> Result<(), Box<dyn Error>> {
    let mut frames = None;
    let mut shot = None;
    let mut demo = false;
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        let mut value = || args.next().ok_or(format!("{option} needs more"));
        match option.as_str() {
            "--frames" => frames = Some(value()?.parse()?),
            "--shot" => {
                let path = PathBuf::from(value()?);
                let tick = value()?.parse()?;
                shot = Some(Screenshot { path, tick });
            }
            "--demo" => demo = true,
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    let mut game = WreckMinute::new();
    if demo {
        game = game.demo();
    }
    let (mut config, app) = into_app(wreck_minute::program(), game)?;
    config.frame_limit = frames;
    config.measure = frames.is_some();
    config.screenshot = shot;
    let report = window::run(config, app)?;
    if let Some(frames) = frames {
        let total: f64 = report.frame_ms.iter().sum();
        let average = total / report.frame_ms.len().max(1) as f64;
        println!("{frames} frames, {average:.2} ms on average");
    }
    Ok(())
}
