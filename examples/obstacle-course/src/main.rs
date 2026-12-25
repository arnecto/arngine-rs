//! `cargo run --release -p obstacle-course`.
//!
//! For checks: `--frames <n>` draws n frames and ends, `--shot <file.bmp> <tick>` saves the
//! picture after that many steps and ends (without input or UI), `--demo` lets the game
//! drive by itself; its times are not kept with the player's.

use std::error::Error;

use obstacle_course::ObstacleCourse;

fn main() -> Result<(), Box<dyn Error>> {
    let mut program = obstacle_course::program();
    let mut demo = false;
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        let mut value = || args.next().ok_or(format!("{option} needs more"));
        match option.as_str() {
            "--frames" => program = program.frames(value()?.parse()?),
            "--shot" => {
                let path = value()?;
                program = program.screenshot(path, value()?.parse()?);
            }
            "--demo" => demo = true,
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    let mut game = ObstacleCourse::new();
    if demo {
        game = game.demo();
        program = program.saves(std::env::temp_dir().join("obstacle-course-demo"));
    }
    program.run(game)?;
    Ok(())
}
