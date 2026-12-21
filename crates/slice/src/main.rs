//! Vertical-slice binary: parses the command line and runs either the windowed
//! slice or the headless determinism check (spec sections 3.5 and 3.7).

mod sound_binding;

use std::path::PathBuf;
use std::process::ExitCode;

use engine::assets;
use engine::car::{self, CarSim, MAX_CARS};
use engine::car_model::{self, CarLibrary};
use engine::car_params::CarFile;
use engine::car_type::CarType;
use engine::renderer::RenderOptions;
use engine::scene_file::{self, SceneData};
use engine::shadow::DEFAULT_SHADOW_MAP_SIZE;
use engine::sim::{DEFAULT_ENTITIES, Simulation};
use engine::stats::frame_stats;
use engine::window::{self, WindowConfig};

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
                              Editor: E edit mode (paused): left click/drag selects and
                              moves the car or an obstacle. Free camera: W/A/S/D fly,
                              Space up, Ctrl down, Shift faster, right drag look, wheel
                              forward/back, C centres on the selection. Up/Down height,
                              Left/Right yaw, Z/X roll and F/V pitch (car). +/- launch
                              speed, T launch direction, Enter start, R restore edited
                              layout, Backspace default, Ctrl+Z/Ctrl+Y undo/redo, Ctrl+S
                              save the scene file named in the panel (scenes/<name>.json)
  --car-type <sedan|crossover>
                              the type of the car (default sedan; needs --car; not with
                              --scene, whose file names the type)
  --add-car <sedan|crossover> add a car beside the first one (a development aid; needs
                              --car, may be repeated up to 3 times, not with --scene).
                              The cars stand 10 m apart along z, facing the wall, at rest.
                              Tab switches the driven car; the others coast. The editor's
                              \"Add car\" will replace this option
  --scene <path>              start the car scene from a scene file (needs --car; also
                              with --ticks/--headless-hash); a launch speed in the file
                              is applied at the start, as Enter would
  --frames <n>                render n frames, print frame-time stats, exit
  --ticks <n> --headless-hash run n simulation steps without a window, print the state hash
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
    /// The types of the cars added beside the first one, in order.
    add_cars: Vec<CarType>,
    scene: Option<PathBuf>,
    frames: Option<u32>,
    ticks: Option<u64>,
    headless_hash: bool,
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
            "--car-type" => parsed.car_type = Some(parse_car_type(iter.next())?),
            "--add-car" => {
                let value = iter.next();
                parsed
                    .add_cars
                    .push(parse_car_type_for("--add-car", value)?);
            }
            "--scene" => parsed.scene = Some(parse_value(&arg, iter.next())?),
            "--shadow-size" => {
                let size: u32 = parse_value(&arg, iter.next())?;
                if size == 0 {
                    return Err("--shadow-size must be at least 1".to_string());
                }
                parsed.shadow_size = Some(size);
            }
            "--headless-hash" => parsed.headless_hash = true,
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
    if parsed.car && (parsed.entities.is_some() || parsed.physics || parsed.no_textures) {
        return Err("--car cannot be combined with --entities, --physics or --no-textures".into());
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
    if !parsed.add_cars.is_empty() && !parsed.car {
        return Err("--add-car needs --car".to_string());
    }
    if !parsed.add_cars.is_empty() && parsed.scene.is_some() {
        return Err("--add-car cannot be combined with --scene: the file names the cars".into());
    }
    if parsed.add_cars.len() >= MAX_CARS {
        return Err(format!(
            "--add-car can be given at most {} times: a scene holds {MAX_CARS} cars",
            MAX_CARS - 1
        ));
    }
    Ok(parsed)
}

/// The value of `--car-type`: the name of a car type.
fn parse_car_type(value: Option<String>) -> Result<CarType, String> {
    parse_car_type_for("--car-type", value)
}

/// The value of `flag`, which names a car type.
fn parse_car_type_for(flag: &str, value: Option<String>) -> Result<CarType, String> {
    let value = value.ok_or_else(|| format!("{flag} needs a value"))?;
    CarType::from_name(&value).ok_or_else(|| {
        format!(
            "unknown car type for {flag}: {value} (allowed: {})",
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
/// the generated body and one error line. The car data comes from the type's file there,
/// or else from the built-in defaults with one error line.
fn car_simulation(car_type: CarType) -> (CarSim, CarFile) {
    let dir = assets::find_assets_dir();
    let model = dir.as_ref().map(|dir| dir.join(car_type.model_file()));
    let (mut sim, error) = car_model::sim_with_model_or_fallback(car_type, model.as_deref());
    if let Some(error) = error {
        eprintln!("error: {error}; using the generated car body");
    }
    let car_file = CarFile::start(dir, &mut sim);
    if car_file.status().error {
        eprintln!("error: {}", car_file.status().text);
    }
    (sim, car_file)
}

/// Adds the cars of `--add-car` beside the first (see `CarLibrary::add_cars_beside`).
fn add_cars(sim: &mut CarSim, types: &[CarType]) -> Result<(), String> {
    if types.is_empty() {
        return Ok(());
    }
    CarLibrary::new(assets::find_assets_dir(), sim).add_cars_beside(sim, types)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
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
        .map(|scene| scene.car_type)
        .or(args.car_type)
        .unwrap_or_default();
    if args.headless_hash {
        // No window and no GPU: only the simulation runs.
        let ticks = args.ticks.unwrap_or(0);
        let hash = if args.car {
            let (mut sim, _) = car_simulation(car_type);
            if let Some(scene) = &scene {
                scene.start(&mut sim);
            }
            if let Err(err) = add_cars(&mut sim, &args.add_cars) {
                eprintln!("error: {err}");
                return ExitCode::FAILURE;
            }
            for tick in 0..ticks {
                sim.step(car::scripted_input(tick));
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
        frame_limit: args.frames,
    };
    let result = if args.car {
        let (mut sim, car_file) = car_simulation(car_type);
        if let Some(scene) = &scene {
            scene.start(&mut sim);
        }
        if let Err(err) = add_cars(&mut sim, &args.add_cars) {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
        let started = args.scene.as_deref().zip(scene.as_ref());
        // Temporary: the game layer will decide which sounds play.
        let sounds = Box::new(sound_binding::SoundBinding::new());
        window::run_car(config, sim, started, car_file, sounds)
    } else {
        window::run(config, simulation(&args))
    };
    match result {
        Ok(frame_ms) => {
            if args.frames.is_some() {
                match frame_stats(&frame_ms) {
                    Some(stats) => println!(
                        "frames: {} intervals, frame time ms: average {:.3}, median {:.3}, p95 {:.3}, p99 {:.3}",
                        frame_ms.len(),
                        stats.average,
                        stats.median,
                        stats.p95,
                        stats.p99
                    ),
                    None => println!("frames: no frame intervals recorded"),
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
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
        assert_eq!(crossover.car_type, Some(CarType::Crossover));
        let sedan = parse(&[
            "--car-type",
            "sedan",
            "--car",
            "--ticks",
            "5",
            "--headless-hash",
        ]);
        assert_eq!(sedan.expect("valid").car_type, Some(CarType::Sedan));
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
    fn add_car_option() {
        assert!(parse(&["--car"]).expect("valid").add_cars.is_empty());
        let one = parse(&["--car", "--add-car", "crossover"]).expect("valid");
        assert_eq!(one.add_cars, [CarType::Crossover]);
        // Repeatable, in order, next to the first car's own type.
        let three = parse(&[
            "--add-car",
            "sedan",
            "--car",
            "--car-type",
            "crossover",
            "--add-car",
            "crossover",
            "--add-car",
            "sedan",
        ])
        .expect("valid");
        assert_eq!(
            three.add_cars,
            [CarType::Sedan, CarType::Crossover, CarType::Sedan]
        );
        assert_eq!(three.car_type, Some(CarType::Crossover));
        let headless = parse(&[
            "--car",
            "--add-car",
            "sedan",
            "--ticks",
            "1000",
            "--headless-hash",
        ]);
        assert!(headless.is_ok());
        // The first car and at most MAX_CARS - 1 more.
        let mut full = vec!["--car"];
        for _ in 0..MAX_CARS - 1 {
            full.extend(["--add-car", "sedan"]);
        }
        assert!(parse(&full).is_ok());
        full.extend(["--add-car", "sedan"]);
        let too_many = parse(&full).expect_err("must fail");
        assert!(
            too_many.contains("--add-car") && too_many.contains('3'),
            "{too_many}"
        );
    }

    #[test]
    fn add_car_option_errors() {
        // Needs --car, a value and a known type; not with --scene (the file names the cars).
        let alone = parse(&["--add-car", "sedan"]).expect_err("must fail");
        assert!(alone.contains("--car"), "{alone}");
        assert!(parse(&["--car", "--add-car"]).is_err());
        let unknown = parse(&["--car", "--add-car", "suv"]).expect_err("must fail");
        assert!(
            unknown.contains("--add-car") && unknown.contains("suv"),
            "{unknown}"
        );
        assert!(parse(&["--car", "--add-car", "Sedan"]).is_err());
        let both = parse(&["--car", "--add-car", "sedan", "--scene", "a.json"]);
        assert!(both.expect_err("must fail").contains("--scene"));
        assert!(parse(&["--car", "--scene", "a.json", "--add-car", "sedan"]).is_err());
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
    fn texture_option() {
        assert!(parse(&["--no-textures"]).expect("valid").no_textures);
        assert!(!parse(&[]).expect("valid").no_textures);
    }
}
