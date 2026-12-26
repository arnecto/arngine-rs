//! Skinned characters in a pose (step A2 of `docs/PLAN_ANIMATION.md`), to look at and to
//! measure: `cargo run --release -p engine --example characters -- --clip run --time 0.2`.
//!
//! `--measure` draws 1, 10 and 20 of them in the arena, still and with bones, without waiting
//! for the screen, prints how long a frame takes and writes that to `characters.txt` in the
//! current folder. For another computer copy this program with the folder `assets` beside it,
//! built with a C runtime of its own: `RUSTFLAGS="-C target-feature=+crt-static"` and another
//! `--target-dir`.

use std::error::Error;
use std::f32::consts::PI;
use std::fmt::Write;
use std::path::PathBuf;
use std::process::Command;

use engine::module::game::{into_app, show_pose};
use engine::module::stats::{after_warm_up, frame_stats};
use engine::module::window::{self, Screenshot};
use engine::{Game, ModelSpawn, Pose, Program, Quat, Tick, Vec3};

const HELP: &str = "characters [options]
  --count <n>           how many characters, 0 to 64 (default 1)
  --who <name>          soldier, raider or both in turn (default)
  --still               the models without bones
  --clip <name>         idle, walk, run, aim, shoot, reload or death; without it they stand
                        as they were modelled
  --time <seconds>      the time in the clip (default 0)
  --spread <seconds>    each one is so much further in the clip than the one before
  --arena               in the arena, not on the empty ground
  --size <w> <h>        size of the window before the display scale (default 1280 720); the
                        size in pixels is printed
  --zoom <notches>      nearer with a positive number
  --turn <dx> <dy>      orbits the camera as a drag of so many pixels
  --no-vsync            does not wait for the screen
  --frames <n>          draws n frames, prints their times and ends
  --shot <file.bmp>     saves the picture and ends
  --measure             the table for 1, 10 and 20 characters; --size, --clip and --frames
                        go with it";

/// Set for a run of `--measure` that must do without storage buffers in the vertex shader.
const NO_VERTEX_STORAGE: &str = "ARNGINE_NO_VERTEX_STORAGE";
/// What a run with `--frames` begins its line of numbers with.
const RESULT: &str = "average, median, 95 %, worst (ms):";

struct Args {
    count: usize,
    who: Vec<&'static str>,
    still: bool,
    clip: Option<String>,
    time: f32,
    spread: f32,
    arena: bool,
    size: (u32, u32),
    zoom: f32,
    turn: (f32, f32),
    no_vsync: bool,
    frames: Option<u32>,
    shot: Option<PathBuf>,
    measure: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, Box<dyn Error>> {
    let mut parsed = Args {
        count: 1,
        who: vec!["soldier", "raider"],
        still: false,
        clip: None,
        time: 0.0,
        spread: 0.0,
        arena: false,
        size: (1280, 720),
        zoom: 0.0,
        turn: (0.0, 0.0),
        no_vsync: false,
        frames: None,
        shot: None,
        measure: false,
    };
    while let Some(option) = args.next() {
        let mut value = || args.next().ok_or(format!("{option} needs more"));
        match option.as_str() {
            "--count" => parsed.count = value()?.parse()?,
            "--who" => {
                parsed.who = match value()?.as_str() {
                    "soldier" => vec!["soldier"],
                    "raider" => vec!["raider"],
                    "both" => vec!["soldier", "raider"],
                    other => return Err(format!("there is no {other}").into()),
                }
            }
            "--still" => parsed.still = true,
            "--clip" => parsed.clip = Some(value()?),
            "--time" => parsed.time = value()?.parse()?,
            "--spread" => parsed.spread = value()?.parse()?,
            "--arena" => parsed.arena = true,
            "--size" => parsed.size = (value()?.parse()?, value()?.parse()?),
            "--zoom" => parsed.zoom = value()?.parse()?,
            "--turn" => parsed.turn = (value()?.parse()?, value()?.parse()?),
            "--no-vsync" => parsed.no_vsync = true,
            "--frames" => parsed.frames = Some(value()?.parse()?),
            "--shot" => parsed.shot = Some(value()?.into()),
            "--measure" => parsed.measure = true,
            "--help" => return Ok(None),
            _ => return Err(format!("unknown option {option}\n{HELP}").into()),
        }
    }
    if parsed.count > 64 {
        return Err("--count is at most 64".into());
    }
    Ok(Some(parsed))
}

/// Puts the characters down in rows, looking at the camera.
struct Characters {
    args: Args,
}

const ROW: usize = 7;

impl Characters {
    fn fill(&self, cx: &mut Tick) -> Result<(), engine::Error> {
        let args = &self.args;
        if args.arena {
            let middle = Pose {
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            };
            cx.spawn("models/arena.glb", ModelSpawn::at(middle))?;
        }
        // In the arena a container stands in the middle.
        let front = if args.arena { -3.0 } else { 0.0 };
        for (index, who) in (0..args.count).zip(args.who.iter().cycle()) {
            let (row, place) = (index / ROW, index % ROW);
            let in_row = (args.count - row * ROW).min(ROW);
            let side = place as f32 - (in_row - 1) as f32 / 2.0;
            let pose = Pose {
                position: Vec3::new(front - 1.3 * row as f32, 0.0, 1.1 * side),
                rotation: Quat::from_rotation_y(PI),
            };
            let file = if args.still {
                format!("models/{who}.glb")
            } else {
                format!("models/{who}_rigged.glb")
            };
            let character = cx.spawn(&file, ModelSpawn::at(pose))?;
            if let Some(clip) = args.clip.as_deref().filter(|_| !args.still) {
                show_pose(cx, character, clip, args.time + args.spread * index as f32)?;
            }
        }
        Ok(())
    }
}

impl Game for Characters {
    fn start(&mut self, cx: &mut Tick) {
        if let Err(error) = self.fill(cx) {
            eprintln!("error: {error}");
            cx.quit();
        }
    }
}

fn show(args: Args) -> Result<(), Box<dyn Error>> {
    let (frames, shot, no_vsync) = (args.frames, args.shot.clone(), args.no_vsync);
    let (size, zoom, turn) = (args.size, args.zoom, args.turn);
    let (mut config, mut app) = into_app(Program::new("Characters"), Characters { args })?;
    (config.width, config.height) = size;
    config.render.no_vsync = no_vsync;
    config.frame_limit = frames;
    config.screenshot = shot.map(|path| Screenshot { path, tick: 2 });
    app.scroll(zoom);
    app.cursor_moved((0.0, 0.0), Some(turn));
    let report = window::run(config, app)?;
    if let Some(times) = after_warm_up(&report.frame_ms).and_then(frame_stats) {
        println!(
            "{RESULT} {:.2} {:.2} {:.2} {:.2}",
            times.average, times.median, times.p95, times.max
        );
    }
    Ok(())
}

/// Runs this program once for each line of the table, as a program can open one window only.
fn measure(args: &Args) -> Result<(), Box<dyn Error>> {
    let program = std::env::current_exe()?;
    let clip = args.clip.as_deref().unwrap_or("run");
    let frames = args.frames.unwrap_or(600).to_string();
    let size = [args.size.0, args.size.1].map(|side| side.to_string());
    let mut table = String::new();
    let mut runs = vec![(0, "arena alone")];
    for count in [1, 10, 20] {
        runs.extend(["still", "bones", "bones, uniform"].map(|how| (count, how)));
    }
    for (count, how) in runs {
        let mut run = Command::new(&program);
        let count_text = count.to_string();
        run.args(["--arena", "--no-vsync", "--spread", "0.03", "--clip", clip]);
        run.args(["--count", &count_text, "--frames", &frames, "--size"]);
        run.args(&size);
        if how == "still" {
            run.arg("--still");
        }
        if how == "bones, uniform" {
            run.env(NO_VERTEX_STORAGE, "1");
        } else {
            run.env_remove(NO_VERTEX_STORAGE);
        }
        let output = run.output()?;
        let told = String::from_utf8_lossy(&output.stderr);
        let printed = String::from_utf8_lossy(&output.stdout);
        let Some(numbers) = printed.lines().find_map(|line| line.strip_prefix(RESULT)) else {
            return Err(format!("{count} characters, {how}: no result\n{told}").into());
        };
        let mut text = String::new();
        if table.is_empty() {
            // The adapter, what it can do and the size in pixels.
            for line in told.lines().filter(|line| !line.contains("saved progress")) {
                writeln!(text, "{line}")?;
            }
            writeln!(text, "characters, how: {RESULT}")?;
        } else {
            // Whatever went wrong in a later run.
            for line in told.lines().filter(|line| line.starts_with("error")) {
                writeln!(text, "{line}")?;
            }
        }
        writeln!(text, "{count:>2} {how:<15}{numbers}")?;
        print!("{text}");
        table.push_str(&text);
    }
    std::fs::write("characters.txt", table)?;
    println!("written to characters.txt");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    match parse(std::env::args().skip(1))? {
        None => println!("{HELP}"),
        Some(args) if args.measure => measure(&args)?,
        Some(args) => show(args)?,
    }
    Ok(())
}
