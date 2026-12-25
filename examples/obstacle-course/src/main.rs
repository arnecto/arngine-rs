//! `cargo run --release -p obstacle-course`. It starts with the menu of levels.
//!
//! For checks: `--frames <n>` draws n frames and ends, `--shot <file.bmp> <tick>` saves the
//! picture after that many steps and ends (without input or UI), `--demo` lets the game
//! drive by itself; its times are not kept with the player's. `--level <1-3 or name>` starts
//! on that level without the menu, as `--demo` does on the first.

use std::error::Error;

use obstacle_course::{LEVELS, ObstacleCourse};

fn main() -> Result<(), Box<dyn Error>> {
    let mut program = obstacle_course::program();
    let mut demo = false;
    let mut level = None;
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
            "--level" => {
                let wanted = value()?;
                let number = wanted.parse::<usize>().ok();
                let found = LEVELS
                    .iter()
                    .enumerate()
                    .find(|(index, level)| number == Some(index + 1) || level.file == wanted)
                    .ok_or(format!("there is no level {wanted}"))?;
                level = Some(found.1.file);
            }
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    let mut game = level.map_or_else(ObstacleCourse::new, ObstacleCourse::on);
    if level.is_none() && !demo {
        game = game.menu();
    }
    if demo {
        game = game.demo();
        program = program.saves(std::env::temp_dir().join("obstacle-course-demo"));
    }
    program.run(game)?;
    Ok(())
}
