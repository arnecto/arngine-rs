//! Characters that play their clips (`docs/PLAN_ANIMATION.md`), to look at and to measure:
//! `cargo run --release -p engine --example characters -- --show` lets one stand, walk, run,
//! aim, reload while it walks, shoot, go from `walk` to `run` and back by a weight, shoot while
//! it goes, and die, over and over. `--shot` saves the picture of any step of it, for example
//! `--show --tick 570 --shot reload.bmp`.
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

use engine::module::game::into_app;
use engine::module::stats::{after_warm_up, frame_stats};
use engine::module::time::DT;
use engine::module::window::{self, Screenshot};
use engine::{
    AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, Event, Game, ModelSpawn, ObjectId,
    Place, Pose, Program, Quat, Tick, Ui, Vec3,
};

const HELP: &str = "characters [options]
  --count <n>           how many characters, 0 to 64 (default 1)
  --who <name>          soldier, raider or both in turn (default)
  --still               the models without bones
  --clip <name>         idle, walk, run, aim, shoot, reload or death, over and over; without
                        it they stand as they were modelled
  --over <name>         another clip over it, from the spine on
  --blend <name> <w>    a loop mixed into that of --clip, with a weight from 0 to 1
  --add <name>          a clip added to all that, once in every half second
  --show                all clips one after another, with fades, walking where they lead
  --spread <seconds>    each one begins so much later than the one before
  --arena               in the arena, not on the empty ground
  --size <w> <h>        size of the window before the display scale (default 1280 720); the
                        size in pixels is printed
  --zoom <notches>      nearer with a positive number
  --turn <dx> <dy>      orbits the camera as a drag of so many pixels
  --no-vsync            does not wait for the screen
  --frames <n>          draws n frames, prints their times and ends
  --shot <file.bmp>     saves the picture and ends
  --tick <n>            of that picture: after so many steps of 1/60 s (default 2)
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
    over: Option<String>,
    blend: Option<(String, f32)>,
    add: Option<String>,
    show: bool,
    spread: f32,
    arena: bool,
    size: (u32, u32),
    zoom: f32,
    turn: (f32, f32),
    no_vsync: bool,
    frames: Option<u32>,
    shot: Option<PathBuf>,
    tick: u64,
    measure: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, Box<dyn Error>> {
    let mut parsed = Args {
        count: 1,
        who: vec!["soldier", "raider"],
        still: false,
        clip: None,
        over: None,
        blend: None,
        add: None,
        show: false,
        spread: 0.0,
        arena: false,
        size: (1280, 720),
        zoom: 0.0,
        turn: (0.0, 0.0),
        no_vsync: false,
        frames: None,
        shot: None,
        tick: 2,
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
            "--over" => parsed.over = Some(value()?),
            "--blend" => parsed.blend = Some((value()?, value()?.parse()?)),
            "--add" => parsed.add = Some(value()?),
            "--show" => parsed.show = true,
            "--spread" => parsed.spread = value()?.parse()?,
            "--arena" => parsed.arena = true,
            "--size" => parsed.size = (value()?.parse()?, value()?.parse()?),
            "--zoom" => parsed.zoom = value()?.parse()?,
            "--turn" => parsed.turn = (value()?.parse()?, value()?.parse()?),
            "--no-vsync" => parsed.no_vsync = true,
            "--frames" => parsed.frames = Some(value()?.parse()?),
            "--shot" => parsed.shot = Some(value()?.into()),
            "--tick" => parsed.tick = value()?.parse()?,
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

/// A character on the stage.
struct Character {
    object: ObjectId,
    /// Where it began.
    start: Pose,
    /// How far it has walked, in metres.
    walked: f32,
    /// The step in which it begins to play.
    begins: u32,
}

/// Puts the characters down in rows, looking at the camera, and lets them play.
struct Characters {
    args: Args,
    all: Vec<Character>,
    step: u32,
}

const ROW: usize = 7;

/// What `--show` begins in a step: a clip of a layer, or nothing any more.
enum Act {
    /// Over and over with the whole body, while the character goes so many metres a second.
    Go(&'static str, f32),
    Once(&'static str),
    Over(&'static str),
    OnceOver(&'static str),
    LetGo,
    /// `walk` and `run` mixed by `weight_at`.
    Gait,
    /// The recoil of a shot on top of all that.
    Shot,
}

const ACTS: [(u32, Act); 21] = [
    (0, Act::Go("idle", 0.0)),
    (60, Act::Go("walk", WALK)),
    (180, Act::Go("run", RUN)),
    (300, Act::Go("walk", WALK)),
    (360, Act::Over("aim")),
    // Until step 660, in which `event` lets it aim again.
    (480, Act::OnceOver("reload")),
    (780, Act::LetGo),
    (840, Act::Go("idle", 0.0)),
    (900, Act::Go("aim", 0.0)),
    // `event` lets it aim again after that, too.
    (960, Act::Once("shoot")),
    (1080, Act::Gait),
    (1200, Act::Shot),
    (1220, Act::Shot),
    (1440, Act::Go("walk", WALK)),
    (1470, Act::Shot),
    (1490, Act::Shot),
    (1530, Act::Over("aim")),
    (1560, Act::Shot),
    (1580, Act::Shot),
    (1640, Act::LetGo),
    (1680, Act::Once("death")),
];
/// Then `--show` begins again.
const SHOW_STEPS: u32 = 1860;
/// How much of `run` there is in `Act::Gait`, in the steps between which it changes evenly.
const WEIGHTS: [(u32, f32); 6] = [
    (1080, 0.0),
    (1140, 0.5),
    (1260, 0.5),
    (1320, 1.0),
    (1380, 1.0),
    (1440, 0.0),
];
/// The speeds that the clips were made for (m/s).
const WALK: f32 = 1.2;
const RUN: f32 = 3.2;
/// How long their rounds take (s).
const WALK_ROUND: f32 = 1.0;
const RUN_ROUND: f32 = 2.0 / 3.0;

const ONCE: AnimationPlay = AnimationPlay {
    fade: 0.15,
    looped: false,
    speed: 1.0,
    from_bone: None,
    blend: None,
};
const OVER: AnimationPlay = AnimationPlay {
    looped: true,
    from_bone: Some("spine"),
    ..ONCE
};

fn weight_at(step: u32) -> f32 {
    let pairs = WEIGHTS.windows(2).map(|pair| (pair[0], pair[1]));
    let mut found = 0.0;
    for ((from, low), (to, high)) in pairs {
        if (from..=to).contains(&step) {
            found = low + (high - low) * (step - from) as f32 / (to - from) as f32;
        }
    }
    found
}

/// How fast a character goes with so much of `run` in `walk` (m/s): the metres of a round
/// times the rounds in a second.
fn gait_speed(weight: f32) -> f32 {
    let mixed = |walk: f32, run: f32| walk + (run - walk) * weight;
    mixed(WALK * WALK_ROUND, RUN * RUN_ROUND) * mixed(1.0 / WALK_ROUND, 1.0 / RUN_ROUND)
}

impl Characters {
    fn fill(&mut self, cx: &mut Tick) -> Result<(), engine::Error> {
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
        self.all.clear();
        for (index, who) in (0..args.count).zip(args.who.iter().cycle()) {
            let (row, place) = (index / ROW, index % ROW);
            let in_row = (args.count - row * ROW).min(ROW);
            let side = place as f32 - (in_row - 1) as f32 / 2.0;
            let start = Pose {
                position: Vec3::new(front - 1.3 * row as f32, 0.0, 1.1 * side),
                rotation: Quat::from_rotation_y(PI),
            };
            let file = if args.still {
                format!("models/{who}.glb")
            } else {
                format!("models/{who}_rigged.glb")
            };
            self.all.push(Character {
                object: cx.spawn(&file, ModelSpawn::at(start))?,
                start,
                walked: 0.0,
                begins: (args.spread * index as f32 / DT).round() as u32,
            });
        }
        if args.show
            && let Some(first) = self.all.first()
        {
            cx.follow(first.object);
        }
        Ok(())
    }

    fn play(&mut self, cx: &mut Tick) -> Result<(), engine::Error> {
        let args = &self.args;
        if args.still {
            return Ok(());
        }
        for character in &mut self.all {
            let Some(step) = self.step.checked_sub(character.begins) else {
                continue;
            };
            if args.show {
                character.act(cx, step % SHOW_STEPS)?;
                continue;
            }
            if let Some(clip) = args.add.as_ref().filter(|_| step % 30 == 0) {
                cx.add_animation(character.object, clip, AnimationAdd::default())?;
            }
            if step == 0 {
                let at_once = |play| AnimationPlay { fade: 0.0, ..play };
                let blend = args.blend.as_ref();
                let play = AnimationPlay {
                    blend: blend.map(|(clip, weight)| AnimationBlend {
                        clip,
                        weight: *weight,
                    }),
                    ..AnimationPlay::default()
                };
                let clips = [(&args.clip, play), (&args.over, OVER)];
                for (clip, play) in clips {
                    if let Some(clip) = clip {
                        cx.play_animation(character.object, clip, at_once(play))?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Character {
    fn act(&mut self, cx: &mut Tick, step: u32) -> Result<(), engine::Error> {
        let object = self.object;
        if step == 0 {
            self.walked = 0.0;
        }
        let mut speed = 0.0;
        for (at, act) in &ACTS {
            if *at <= step {
                match act {
                    Act::Go(_, metres) => speed = *metres,
                    Act::Once(_) => speed = 0.0,
                    Act::Gait => {
                        let (clip, weight) = ("run", weight_at(step));
                        speed = gait_speed(weight);
                        // In every step, with the weight of that step.
                        if step < WEIGHTS[WEIGHTS.len() - 1].0 {
                            let play = AnimationPlay {
                                blend: Some(AnimationBlend { clip, weight }),
                                ..AnimationPlay::default()
                            };
                            cx.play_animation(object, "walk", play)?;
                        }
                    }
                    _ => {}
                }
            }
            if *at != step {
                continue;
            }
            match act {
                Act::Go(clip, _) => cx.play_animation(object, clip, AnimationPlay::default())?,
                Act::Once(clip) => cx.play_animation(object, clip, ONCE)?,
                Act::Over(clip) => cx.play_animation(object, clip, OVER)?,
                Act::OnceOver(clip) => {
                    let play = AnimationPlay {
                        looped: false,
                        ..OVER
                    };
                    cx.play_animation(object, clip, play)?;
                }
                Act::Gait => {}
                Act::Shot => cx.add_animation(object, "shoot", AnimationAdd::default())?,
                Act::LetGo => {
                    cx.stop_animation(object, AnimationLayer::Upper, 0.2);
                }
            }
        }
        self.walked += speed * DT;
        let mut pose = self.start;
        pose.position += pose.rotation * Vec3::X * self.walked;
        cx.place(object, pose);
        Ok(())
    }
}

/// Ends the program if something was refused.
fn report(cx: &mut Tick, result: Result<(), engine::Error>) {
    if let Err(error) = result {
        eprintln!("error: {error}");
        cx.quit();
    }
}

impl Game for Characters {
    fn start(&mut self, cx: &mut Tick) {
        self.step = 0;
        let filled = self.fill(cx);
        report(cx, filled);
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        let Event::AnimationDone { object, layer } = event else {
            return;
        };
        println!("step {}: a clip of the {layer:?} layer is over", self.step);
        // After `death` nothing comes.
        let lower = cx.animation(object, AnimationLayer::Lower);
        let next = match layer {
            AnimationLayer::Upper => OVER,
            AnimationLayer::Lower if lower.is_some_and(|now| now.clip == "shoot") => {
                AnimationPlay::default()
            }
            AnimationLayer::Lower | AnimationLayer::Added => return,
        };
        let played = cx.play_animation(object, "aim", next);
        report(cx, played);
    }

    fn tick(&mut self, cx: &mut Tick) {
        let played = self.play(cx);
        report(cx, played);
        self.step += 1;
    }

    fn ui(&self, cx: &mut Ui) {
        let Some(first) = self.all.first().filter(|_| !self.args.still) else {
            return;
        };
        let layers = [
            AnimationLayer::Added,
            AnimationLayer::Upper,
            AnimationLayer::Lower,
        ];
        let lines = layers.map(|layer| match cx.animation(first.object, layer) {
            Some(now) => format!("{layer:?}: {} {:.2} s", now.clip, now.time),
            None => format!("{layer:?}: nothing"),
        });
        cx.panel(Place::Top, |panel| {
            panel.text(&format!("step {}", self.step));
            lines.iter().for_each(|line| panel.text(line));
        });
    }
}

fn show(args: Args) -> Result<(), Box<dyn Error>> {
    let (frames, shot, no_vsync) = (args.frames, args.shot.clone(), args.no_vsync);
    let tick = args.tick;
    let (size, zoom, turn) = (args.size, args.zoom, args.turn);
    let game = Characters {
        args,
        all: Vec::new(),
        step: 0,
    };
    let (mut config, mut app) = into_app(Program::new("Characters"), game)?;
    (config.width, config.height) = size;
    config.render.no_vsync = no_vsync;
    config.frame_limit = frames;
    config.screenshot = shot.map(|path| Screenshot { path, tick });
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
