//! Vertical-slice binary: parses the command line and runs either the windowed
//! slice or the headless determinism check (spec sections 3.5 and 3.7). The sphere demo
//! lives here (`sim`, `physics`, `renderer`, `sphere`); the car scene is in the engine
//! (`cars::car_module`).

mod physics;
mod renderer;
mod sim;
mod sound_binding;
mod sphere;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use cars::car::{CarSim, MAX_CARS};
use cars::car_list;
use cars::car_model::{self, CarLibrary};
use cars::car_module::{CarMeasurements, CarModule};
use cars::car_params::CarFiles;
use cars::car_profile::{Phase, Profile};
use cars::car_type::CarType;
use cars::game::Cars;
use cars::players::{PlayerInput, Players, scripted_player_input};
use cars::scene_file::{self, SceneData};
use engine::module::app::RunReport;
use engine::module::assets::Folders;
use engine::module::gpu::RenderOptions;
use engine::module::log;
use engine::module::scene::SceneApp;
use engine::module::shadow::DEFAULT_SHADOW_MAP_SIZE;
use engine::module::stats::{WARM_UP_FRAMES, after_warm_up, frame_stats};
use engine::module::window::{self, Screenshot, WindowConfig};

use crate::sim::{DEFAULT_ENTITIES, Simulation};
use crate::sphere::SphereDemo;

const USAGE: &str = "\
usage: slice [options]
  --entities <n>              number of entities (default 10000)
  --no-vsync                  prefer a non-vsync present mode
  --no-shadows                disable the shadow pass and the shadow lookup
  --shadow-size <n>           shadow map side length in texels (default 2048)
  --no-textures               use a white texture instead of the mesh's base-colour texture
  --physics                   rigid-body sphere physics (rapier3d) instead of the simple bounce
  --car                       car crash prototype scene; not with --entities, --physics
                              or --no-textures. Keys: W/Up throttle, S/Down brake and
                              reverse, A/D or Left/Right steer, Space handbrake, R reset,
                              Tab next car (several cars, run mode), M mute (sounds: a
                              temporary test binding).
                              Camera: drag with the left or right mouse button to orbit,
                              wheel to zoom, C for the chase view.
                              Editor: E edit mode (paused): add, delete, place and drive
                              up to 4 cars; left click/drag selects and moves a car or an
                              obstacle. Free camera: W/A/S/D fly,
                              Space up, Ctrl down, Shift faster, right drag look, wheel
                              forward/back, C centres on the selection, H hides the panels, 1, 2 and 3 choose the select, move and rotate tools. Up/Down height,
                              Left/Right yaw, Z/X roll and F/V pitch (car). +/- launch
                              speed, T launch direction, Enter start, R restore edited
                              layout, Backspace default, Ctrl+Z/Ctrl+Y undo/redo, Ctrl+S
                              save the scene file named in the panel (scenes/<name>.json)
  --car-type <name>           a car of assets/car_list.json (sedan, crossover; default
                              the first; needs --car; not with
                              --scene, whose file names the type)
  --scene <path>              start the car scene from a scene file (needs --car; also
                              with --ticks/--headless-hash); a launch speed in the file
                              is applied at the start, as Enter would
  --frames <n>                render n frames, print frame-time stats, exit; also without
                              the first 30 frames, and in the car scene triangles, draw
                              calls and mesh rebuilds
  --profile                   print CPU times per phase at exit (needs --car; with
                              --frames or with --ticks/--headless-hash)
  --screenshot <path.bmp> --at-tick <n>
                              developer check: one simulation step per drawn frame, scripted
                              car input, no keyboard, mouse, editor UI, sound or hot
                              reload; saves the picture after n steps and exits (both
                              needed; not with --headless-hash, --frames or --profile)
  --ticks <n> --headless-hash run n simulation steps without a window, print the state hash
  --players <n>               drive n cars of the scene, each with a scripted input of its
                              own: the driven car, then the others in their order (1 to 4,
                              default 1; needs --car and --headless-hash)
  --help                      print this message";

#[derive(Debug, Default, PartialEq)]
struct Args {
    entities: Option<u32>,
    no_vsync: bool,
    no_shadows: bool,
    shadow_size: Option<u32>,
    no_textures: bool,
    physics: bool,
    car: bool,
    car_type: Option<CarType>,
    scene: Option<PathBuf>,
    frames: Option<u32>,
    profile: bool,
    ticks: Option<u64>,
    headless_hash: bool,
    players: Option<usize>,
    screenshot: Option<PathBuf>,
    at_tick: Option<u64>,
    help: bool,
}

/// Parses arguments (without the program name). Errors are short messages.
fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--entities" => parsed.entities = Some(parse_value(&arg, iter.next())?),
            "--frames" => {
                let frames: u32 = parse_value(&arg, iter.next())?;
                if frames == 0 {
                    return Err("--frames must be at least 1".to_string());
                }
                parsed.frames = Some(frames);
            }
            "--ticks" => parsed.ticks = Some(parse_value(&arg, iter.next())?),
            "--no-vsync" => parsed.no_vsync = true,
            "--no-shadows" => parsed.no_shadows = true,
            "--no-textures" => parsed.no_textures = true,
            "--physics" => parsed.physics = true,
            "--car" => parsed.car = true,
            "--profile" => parsed.profile = true,
            "--car-type" => parsed.car_type = Some(parse_car_type(iter.next())?),
            "--scene" => parsed.scene = Some(parse_value(&arg, iter.next())?),
            "--shadow-size" => {
                let size: u32 = parse_value(&arg, iter.next())?;
                if size == 0 {
                    return Err("--shadow-size must be at least 1".to_string());
                }
                parsed.shadow_size = Some(size);
            }
            "--headless-hash" => parsed.headless_hash = true,
            "--players" => {
                let players: usize = parse_value(&arg, iter.next())?;
                if !(1..=MAX_CARS).contains(&players) {
                    return Err(format!("--players must be 1 to {MAX_CARS}"));
                }
                parsed.players = Some(players);
            }
            "--screenshot" => parsed.screenshot = Some(parse_value(&arg, iter.next())?),
            "--at-tick" => parsed.at_tick = Some(parse_value(&arg, iter.next())?),
            "--help" | "-h" => parsed.help = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if parsed.headless_hash && parsed.ticks.is_none() {
        return Err("--headless-hash needs --ticks <n>".to_string());
    }
    if parsed.ticks.is_some() && !parsed.headless_hash {
        return Err("--ticks is only used with --headless-hash".to_string());
    }
    if parsed.headless_hash
        && (parsed.frames.is_some()
            || parsed.no_vsync
            || parsed.no_shadows
            || parsed.shadow_size.is_some()
            || parsed.no_textures)
    {
        return Err(
            "--headless-hash cannot be combined with --frames, --no-vsync, --no-shadows, --shadow-size or --no-textures"
                .to_string(),
        );
    }
    if parsed.screenshot.is_some() != parsed.at_tick.is_some() {
        return Err("--screenshot <path.bmp> and --at-tick <n> need each other".to_string());
    }
    if parsed.screenshot.is_some()
        && (parsed.headless_hash || parsed.frames.is_some() || parsed.profile)
    {
        return Err(
            "--screenshot cannot be combined with --headless-hash, --frames or --profile".into(),
        );
    }
    if parsed.car && (parsed.entities.is_some() || parsed.physics || parsed.no_textures) {
        return Err("--car cannot be combined with --entities, --physics or --no-textures".into());
    }
    if parsed.profile && !parsed.car {
        return Err("--profile needs --car".to_string());
    }
    if parsed.players.is_some() && !(parsed.car && parsed.headless_hash) {
        return Err("--players needs --car and --headless-hash".to_string());
    }
    if parsed.scene.is_some() && !parsed.car {
        return Err("--scene needs --car".to_string());
    }
    if parsed.car_type.is_some() && !parsed.car {
        return Err("--car-type needs --car".to_string());
    }
    if parsed.car_type.is_some() && parsed.scene.is_some() {
        return Err("--car-type cannot be combined with --scene: the file names the type".into());
    }
    Ok(parsed)
}

/// The value of `--car-type`: the name of a car type.
fn parse_car_type(value: Option<String>) -> Result<CarType, String> {
    let value = value.ok_or_else(|| "--car-type needs a value".to_string())?;
    CarType::from_name(&value).ok_or_else(|| {
        format!(
            "unknown car type for --car-type: {value} (allowed: {})",
            CarType::names()
        )
    })
}

fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T, String> {
    let value = value.ok_or_else(|| format!("{flag} needs a value"))?;
    value
        .parse()
        .map_err(|_| format!("invalid value for {flag}: {value}"))
}

/// The sphere scene selected by `--entities` and `--physics`.
fn simulation(args: &Args) -> Simulation {
    let entities = args.entities.unwrap_or(DEFAULT_ENTITIES);
    if args.physics {
        Simulation::with_physics(entities)
    } else {
        Simulation::new(entities)
    }
}

/// The car scene with a car of `car_type` and its model from the assets; without one, with
/// the generated body and one error line. The car data of every type comes from its file
/// there, or else from the built-in defaults with one error line each.
fn car_simulation(
    car_type: CarType,
    dir: Option<PathBuf>,
    load: &mut Profile,
) -> (CarSim, CarFiles) {
    let model = dir.as_ref().map(|dir| dir.join(car_type.model_file()));
    let (mut sim, error, [model_time, build_time]) =
        car_model::sim_with_model_or_fallback_timed(car_type, model.as_deref());
    load.record(Phase::ModelLoad, model_time);
    load.record(Phase::SimBuild, build_time);
    if let Some(error) = error {
        log::error("car", format_args!("{error}; using the generated car body"));
    }
    let car_files = CarFiles::start(dir, &mut sim);
    for status in car_files.statuses() {
        if status.error {
            log::error("car", format_args!("{}", status.text));
        }
    }
    (sim, car_files)
}

/// `car_simulation` started with `scene`, if there is one: the cars of every type the file
/// names are built from that type's assets.
fn car_scene(
    car_type: CarType,
    scene: Option<&SceneData>,
    dir: Option<PathBuf>,
    load: &mut Profile,
) -> (CarSim, CarFiles) {
    let (mut sim, car_files) = car_simulation(car_type, dir.clone(), load);
    if let Some(scene) = scene {
        let types = scene.cars.iter().map(|car| car.car_type);
        let start = Instant::now();
        CarLibrary::new(dir, &sim).provide(&mut sim, types, &car_files);
        load.record(Phase::ModelLoad, start.elapsed());
        let start = Instant::now();
        scene.start(&mut sim);
        load.record(Phase::SimBuild, start.elapsed());
    }
    (sim, car_files)
}

fn main() -> ExitCode {
    let folders = Folders::find();
    let words: Vec<String> = std::env::args().skip(1).collect();
    // Before the arguments and the scene file, which name cars of the list.
    if words.iter().any(|word| word == "--car")
        && let Some(error) = car_list::install_from(folders.assets.as_deref())
    {
        eprintln!("error: {error}");
    }
    let args = match parse_args(words) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // Read before anything else starts, so that a bad file stops the program at once.
    let scene: Option<SceneData> = match &args.scene {
        Some(path) => match scene_file::load_file(path) {
            Ok(scene) => Some(scene),
            Err(err) => {
                eprintln!("error: cannot load scene {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    // A scene file names the type of its car; otherwise `--car-type` does.
    let car_type = scene
        .as_ref()
        .map(SceneData::driven_type)
        .or(args.car_type)
        .unwrap_or_default();
    if args.headless_hash {
        // No window and no GPU: only the simulation runs. The window's program says itself
        // what in the file it does not know; it knows more kinds than the cars alone.
        if let (Some(path), Some(scene)) = (&args.scene, &scene)
            && let Some(warning) = scene.unknown.warning()
        {
            log::warning("scene", format_args!("scene {}: {warning}", path.display()));
        }
        let ticks = args.ticks.unwrap_or(0);
        let mut profile = Profile::default();
        let hash = if args.car {
            let dir = folders.assets.clone();
            let (mut sim, _) = car_scene(car_type, scene.as_ref(), dir, &mut profile);
            if args.profile {
                sim.enable_profile();
            }
            let count = args.players.unwrap_or(1);
            let players = match Players::of(&sim, count) {
                Ok(players) => players,
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let mut inputs = [PlayerInput::default(); MAX_CARS];
            for tick in 0..ticks {
                for (player, input) in inputs[..count].iter_mut().enumerate() {
                    *input = scripted_player_input(player, tick);
                }
                players.step(&mut sim, &inputs[..count]);
            }
            if let Some(steps) = sim.take_profile() {
                profile.add(&steps);
            }
            sim.state_hash()
        } else {
            let mut sim = simulation(&args);
            for _ in 0..ticks {
                sim.step();
            }
            sim.state_hash()
        };
        println!("hash: {hash:016x}");
        if args.profile {
            println!("{}", profile.report());
        }
        return ExitCode::SUCCESS;
    }

    let config = WindowConfig {
        title: "slice".to_string(),
        width: 1280,
        height: 720,
        render: RenderOptions {
            no_vsync: args.no_vsync,
            no_shadows: args.no_shadows,
            shadow_size: args.shadow_size.unwrap_or(DEFAULT_SHADOW_MAP_SIZE),
            no_textures: args.no_textures,
        },
        folders: folders.clone(),
        frame_limit: args.frames,
        measure: args.frames.is_some() || args.profile,
        screenshot: args
            .screenshot
            .clone()
            .zip(args.at_tick)
            .map(|(path, tick)| Screenshot { path, tick }),
    };
    let mut load = Profile::default();
    let result = if args.car {
        car_app(&args, car_type, &folders).and_then(|app| window::run(config, Box::new(app)))
    } else {
        window::run(config, Box::new(SphereDemo::new(simulation(&args))))
    };
    match result {
        Ok(mut report) => {
            // Only the car scene measures anything of its own.
            let car = CarMeasurements::take(&mut report);
            if args.frames.is_some() {
                print_frames(&report, car.as_ref());
            }
            if args.profile
                && let Some(car) = &car
            {
                if let Some(sim) = &car.sim {
                    load.add(sim);
                }
                if let Some(render) = &car.render {
                    load.add(&render.profile);
                }
                println!("{}", load.report());
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The program on the car scene: the engine's scene with the cars, with the scene file of
/// `--scene`, which `main` has read once already.
fn car_app(args: &Args, car_type: CarType, folders: &Folders) -> Result<SceneApp, String> {
    let mut cars = Cars::new().with_type(car_type);
    // Temporary: the game layer will decide which sounds play.
    if args.screenshot.is_none() {
        let sounds = sound_binding::SoundBinding::new(folders.assets.as_deref());
        cars = cars.with_hooks(Box::new(sounds));
    }
    let cars = cars.module(folders.assets.clone());
    let mut app = SceneApp::open(folders, vec![Box::new(cars)], args.scene.as_deref())?;
    // Only now, so that loading is not counted as steps and rebuilds.
    if args.profile
        && let Some((cars, _)) = app.scene_mut().module_mut::<CarModule>()
    {
        cars.enable_profile();
    }
    Ok(app)
}

/// The lines of `--frames`: all frame times, then those after the warm-up, then what the
/// car renderer drew and rebuilt.
fn print_frames(report: &RunReport, car: Option<&CarMeasurements>) {
    let line = |label: &str, frame_ms: &[f64]| match frame_stats(frame_ms) {
        Some(stats) => println!(
            "{label}: {} intervals, frame time ms: average {:.3}, median {:.3}, p95 {:.3}, p99 {:.3}, max {:.3}",
            frame_ms.len(),
            stats.average,
            stats.median,
            stats.p95,
            stats.p99,
            stats.max
        ),
        None => println!("{label}: no frame intervals recorded"),
    };
    line("frames", &report.frame_ms);
    if let Some(rest) = after_warm_up(&report.frame_ms) {
        line(&format!("frames without the first {WARM_UP_FRAMES}"), rest);
    }
    if let Some(car) = car
        && let Some(render) = &car.render
    {
        println!("{}", render.report(&car.car_names));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        assert_eq!(parse(&[]), Ok(Args::default()));
    }

    #[test]
    fn headless_hash() {
        let args =
            parse(&["--ticks", "1000", "--headless-hash", "--entities", "100"]).expect("valid");
        assert_eq!(args.ticks, Some(1000));
        assert_eq!(args.entities, Some(100));
        assert!(args.headless_hash);
    }

    #[test]
    fn errors() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--entities"]).is_err());
        assert!(parse(&["--entities", "x"]).is_err());
        assert!(parse(&["--headless-hash"]).is_err());
        assert!(parse(&["--ticks", "5"]).is_err());
        assert!(parse(&["--frames", "0"]).is_err());
        assert!(parse(&["--shadow-size"]).is_err());
        assert!(parse(&["--shadow-size", "0"]).is_err());
        assert!(parse(&["--shadow-size", "-4"]).is_err());
        assert!(parse(&["--no-shadows", "--ticks", "5", "--headless-hash"]).is_err());
        assert!(parse(&["--shadow-size", "512", "--ticks", "5", "--headless-hash"]).is_err());
        assert!(parse(&["--no-textures", "--ticks", "5", "--headless-hash"]).is_err());
        assert!(parse(&["--no-texture"]).is_err());
    }

    #[test]
    fn shadow_options() {
        let args = parse(&["--no-shadows", "--shadow-size", "1024"]).expect("valid");
        assert!(args.no_shadows);
        assert_eq!(args.shadow_size, Some(1024));
        let defaults = parse(&[]).expect("valid");
        assert!(!defaults.no_shadows);
        assert_eq!(defaults.shadow_size, None);
    }

    #[test]
    fn physics_option() {
        assert!(parse(&["--physics"]).expect("valid").physics);
        assert!(!parse(&[]).expect("valid").physics);
        let headless = parse(&["--physics", "--ticks", "300", "--headless-hash"]).expect("valid");
        assert!(headless.physics && headless.headless_hash);
        assert!(parse(&["--physic"]).is_err());
    }

    #[test]
    fn car_option() {
        assert!(parse(&["--car"]).expect("valid").car);
        assert!(!parse(&[]).expect("valid").car);
        assert!(parse(&["--car", "--frames", "10", "--no-shadows", "--no-vsync"]).is_ok());
        assert!(parse(&["--car", "--shadow-size", "512"]).is_ok());
        assert!(parse(&["--car", "--ticks", "5", "--headless-hash"]).is_ok());
        assert!(parse(&["--car", "--physics"]).is_err());
        assert!(parse(&["--car", "--entities", "5"]).is_err());
        assert!(parse(&["--car", "--no-textures"]).is_err());
    }

    #[test]
    fn car_type_option() {
        assert_eq!(parse(&["--car"]).expect("valid").car_type, None);
        let crossover = parse(&["--car", "--car-type", "crossover"]).expect("valid");
        assert_eq!(crossover.car_type, CarType::from_name("crossover"));
        let sedan = parse(&[
            "--car-type",
            "sedan",
            "--car",
            "--ticks",
            "5",
            "--headless-hash",
        ]);
        assert_eq!(sedan.expect("valid").car_type, CarType::from_name("sedan"));
        // Needs --car and a value, and the value must be a type.
        assert!(parse(&["--car-type", "crossover"]).is_err());
        assert!(parse(&["--car", "--car-type"]).is_err());
        // Not with --scene, whose file names the type.
        let both = parse(&["--car", "--car-type", "sedan", "--scene", "a.json"]);
        assert!(both.expect_err("must fail").contains("--scene"));
        let unknown = parse(&["--car", "--car-type", "suv"]).expect_err("must fail");
        assert!(
            unknown.contains("suv") && unknown.contains("sedan, crossover"),
            "{unknown}"
        );
        assert!(parse(&["--car", "--car-type", "Sedan"]).is_err());
    }

    #[test]
    fn the_add_car_option_is_gone() {
        // The editor adds cars; scene files hold them.
        assert!(parse(&["--car", "--add-car", "sedan"]).is_err());
    }

    #[test]
    fn profile_option() {
        assert!(!parse(&["--car"]).expect("valid").profile);
        assert!(
            parse(&["--car", "--frames", "10", "--profile"])
                .expect("valid")
                .profile
        );
        let headless = parse(&["--car", "--ticks", "5", "--headless-hash", "--profile"]);
        assert!(headless.expect("valid").profile);
        assert!(parse(&["--profile"]).is_err());
        assert!(parse(&["--profile", "--ticks", "5", "--headless-hash"]).is_err());
    }

    #[test]
    fn players_option() {
        let run = ["--car", "--ticks", "5", "--headless-hash", "--players"];
        let with = |players: &str| parse(&[&run[..], &[players]].concat());
        assert_eq!(with("2").expect("valid").players, Some(2));
        assert!(with("0").is_err());
        assert!(with("5").is_err());
        assert!(parse(&["--car", "--players", "2"]).is_err());
        assert!(parse(&["--ticks", "5", "--headless-hash", "--players", "2"]).is_err());
    }

    #[test]
    fn scene_option() {
        let args = parse(&["--car", "--scene", "scenes/a.json"]).expect("valid");
        assert_eq!(args.scene, Some(PathBuf::from("scenes/a.json")));
        let headless = parse(&[
            "--scene",
            "a.json",
            "--car",
            "--ticks",
            "9",
            "--headless-hash",
        ]);
        assert!(headless.is_ok());
        assert!(parse(&["--scene", "a.json"]).is_err());
        assert!(parse(&["--car", "--scene"]).is_err());
        assert!(parse(&["--scene", "a.json", "--physics"]).is_err());
    }

    #[test]
    fn screenshot_option() {
        let args = parse(&["--screenshot", "a.bmp", "--at-tick", "0"]).expect("valid");
        assert_eq!(args.screenshot, Some(PathBuf::from("a.bmp")));
        assert_eq!(args.at_tick, Some(0));
        let shot = ["--screenshot", "a.bmp", "--at-tick", "5"];
        let with = |rest: &[&str]| parse(&[&shot[..], rest].concat());
        assert!(with(&["--car", "--scene", "a.json", "--no-shadows"]).is_ok());
        assert!(with(&["--physics", "--entities", "5"]).is_ok());
        assert!(with(&["--frames", "5"]).is_err());
        assert!(with(&["--car", "--profile"]).is_err());
        assert!(with(&["--ticks", "5", "--headless-hash"]).is_err());
        assert!(parse(&["--screenshot", "a.bmp"]).is_err());
        assert!(parse(&["--at-tick", "5"]).is_err());
        assert!(parse(&["--screenshot"]).is_err());
        assert!(parse(&["--screenshot", "a.bmp", "--at-tick", "-1"]).is_err());
    }

    #[test]
    fn texture_option() {
        assert!(parse(&["--no-textures"]).expect("valid").no_textures);
        assert!(!parse(&[]).expect("valid").no_textures);
    }
}
