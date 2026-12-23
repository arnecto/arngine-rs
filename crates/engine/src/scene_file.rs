//! Scenes of the car scene as level files (spec section 3.12, editor stage 3): the typed view
//! of a level that `CarSim` starts from, and the versions 1 and 2 of the format, which only
//! the car scene wrote and which are only read. Version 3 and all checks are in `level`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::base::Pose;
use crate::car::launch::Launch;
use crate::car::{CarSim, Layout, ObstacleKind};
use crate::car_objects::{self, CATALOG};
use crate::car_type::CarType;
use crate::editor::Editor;
use crate::level::{
    self, DIR_NAME, Draft, DraftObject, Level, LevelError, LevelObject, Passive, UnknownObjects,
};
use crate::object::Value;
use crate::sun::Sun;
use crate::zone::Zone;

// ---------------------------------------------------------------------------------------
// The file formats of versions 1 and 2. Files of them exist, so these types do not change.

/// Version 2: one to four cars, one of them driven, then the obstacles.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV2 {
    #[serde(rename = "version")]
    _version: u32,
    cars: Vec<CarV2>,
    /// The name of the driven car, for example "sedan 1".
    driven: String,
    /// `null` (or left out) is the default light.
    #[serde(default)]
    sun: Option<SunV1>,
    obstacles: Vec<ObstacleV1>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarV2 {
    /// The name of the car's type (`CarType::name`).
    #[serde(rename = "type")]
    car_type: String,
    /// Tells cars of one type apart, unique per type.
    number: u32,
    position: [f32; 3],
    rotation: [f32; 4],
    launch: LaunchV1,
}

/// Version 1: one car, with the launch beside it. The launch, the sun and the obstacles are
/// as in version 2.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    #[serde(rename = "version")]
    _version: u32,
    car: CarV1,
    launch: LaunchV1,
    #[serde(default)]
    sun: Option<SunV1>,
    obstacles: Vec<ObstacleV1>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarV1 {
    /// The name of the car's type; left out for the sedan.
    #[serde(default, rename = "type")]
    car_type: Option<String>,
    position: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchV1 {
    speed_kmh: u32,
    direction: DirectionV1,
    /// Degrees per second: pitch (nose up), roll (to the right), yaw (to the left).
    #[serde(default)]
    spin_dps: [i32; 3],
}

/// In the order of the choices of `car_objects::DIRECTION`.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DirectionV1 {
    Forward,
    Right,
    Back,
    Left,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SunV1 {
    azimuth_deg: f32,
    elevation_deg: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObstacleV1 {
    kind: KindV1,
    /// Tells obstacles of one kind apart ("wall 2"), unique per kind.
    number: u32,
    position: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum KindV1 {
    Wall,
    Pillar,
    Ramp,
    ThinPillar,
    NarrowBarrier,
    LowBlock,
}

impl From<KindV1> for ObstacleKind {
    fn from(kind: KindV1) -> Self {
        match kind {
            KindV1::Wall => Self::Wall,
            KindV1::Pillar => Self::Pillar,
            KindV1::Ramp => Self::Ramp,
            KindV1::ThinPillar => Self::ThinPillar,
            KindV1::NarrowBarrier => Self::NarrowBarrier,
            KindV1::LowBlock => Self::LowBlock,
        }
    }
}

/// Reads a file of version 1 or 2 (`Catalog::older`).
pub(crate) fn read_older(version: u64, text: &str) -> Option<Result<Draft, LevelError>> {
    match version {
        1 => Some(
            serde_json::from_str(text)
                .map_err(LevelError::Json)
                .and_then(draft_v1),
        ),
        2 => Some(
            serde_json::from_str(text)
                .map_err(LevelError::Json)
                .and_then(draft_v2),
        ),
        _ => None,
    }
}

/// A version-1 file is one car of its type, driven, with the file's launch.
fn draft_v1(file: FileV1) -> Result<Draft, LevelError> {
    let car = CarV2 {
        car_type: file.car.car_type.unwrap_or_else(|| "sedan".to_string()),
        number: 1,
        position: file.car.position,
        rotation: file.car.rotation,
        launch: file.launch,
    };
    let mut objects = vec![draft_car(&car, true)?];
    objects.extend(file.obstacles.iter().map(draft_obstacle));
    Ok(draft(objects, file.sun))
}

fn draft_v2(file: FileV2) -> Result<Draft, LevelError> {
    let name = |car: &CarV2| format!("{} {}", car.car_type, car.number);
    let driven = file.cars.iter().position(|car| name(car) == file.driven);
    let cars = file.cars.iter().enumerate();
    let mut objects = cars
        .map(|(index, car)| draft_car(car, driven == Some(index)))
        .collect::<Result<Vec<_>, _>>()?;
    if driven.is_none() && !objects.is_empty() {
        return Err(LevelError::Unknown {
            what: "driven".to_string(),
            detail: format!("there is no car named \"{}\"", level::quoted(&file.driven)),
        });
    }
    objects.extend(file.obstacles.iter().map(draft_obstacle));
    Ok(draft(objects, file.sun))
}

fn draft(objects: Vec<DraftObject>, sun: Option<SunV1>) -> Draft {
    Draft {
        objects,
        sun: sun.map(|sun| [sun.azimuth_deg, sun.elevation_deg]),
        ..Draft::default()
    }
}

fn draft_car(car: &CarV2, driven: bool) -> Result<DraftObject, LevelError> {
    let Some(car_type) = CarType::from_name(&car.car_type) else {
        return Err(LevelError::Unknown {
            what: "car".to_string(),
            detail: format!(
                "unknown type \"{}\" (the known types are {})",
                level::quoted(&car.car_type),
                CarType::names()
            ),
        });
    };
    let launch = &car.launch;
    // Too fast for an `i32` is too fast anyway: the check of the range rejects it.
    let speed = i32::try_from(launch.speed_kmh).unwrap_or(i32::MAX);
    Ok(DraftObject {
        kind: car_objects::car_kind(),
        number: car.number,
        position: car.position,
        rotation: car.rotation,
        values: vec![
            (car_objects::TYPE, Value::Choice(car_type.index())),
            (car_objects::DRIVEN, Value::Flag(driven)),
            (car_objects::SPEED, Value::Integer(speed)),
            (
                car_objects::DIRECTION,
                Value::Choice(launch.direction as usize),
            ),
            (car_objects::SPIN, Value::Integers(launch.spin_dps)),
        ],
    })
}

fn draft_obstacle(obstacle: &ObstacleV1) -> DraftObject {
    DraftObject {
        kind: car_objects::kind_of(obstacle.kind.into()),
        number: obstacle.number,
        position: obstacle.position,
        rotation: obstacle.rotation,
        values: Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------
// A scene: a level in the car scene's own types.

/// One obstacle of a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneObstacle {
    pub kind: ObstacleKind,
    pub number: u32,
    pub pose: Pose,
}

/// One car of a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCar {
    pub car_type: CarType,
    pub number: u32,
    pub pose: Pose,
    pub launch: Launch,
}

/// What a level file holds, in the car scene's types.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneData {
    /// One to `MAX_CARS` cars.
    pub cars: Vec<SceneCar>,
    /// The index into `cars` of the driven car.
    pub driven: usize,
    pub obstacles: Vec<SceneObstacle>,
    pub zones: Vec<Zone>,
    /// Objects of kinds the car scene does not have; kept for saving.
    pub unknown: UnknownObjects,
    pub sun: Sun,
}

impl From<Level> for SceneData {
    /// The cars keep their order, and so do the obstacles, wherever they stand in the list.
    fn from(level: Level) -> Self {
        let mut scene = Self {
            cars: Vec::new(),
            driven: 0,
            obstacles: Vec::new(),
            zones: level.zones,
            unknown: level.unknown,
            sun: level.sun,
        };
        for object in &level.objects {
            let LevelObject { number, pose, .. } = *object;
            match car_objects::obstacle_of(object.kind) {
                Some(kind) => scene.obstacles.push(SceneObstacle { kind, number, pose }),
                None => {
                    if object.values.flag(car_objects::DRIVEN) {
                        scene.driven = scene.cars.len();
                    }
                    scene.cars.push(SceneCar {
                        car_type: car_objects::car_type(&object.values),
                        number,
                        pose,
                        launch: car_objects::launch(&object.values),
                    });
                }
            }
        }
        scene
    }
}

impl SceneData {
    /// The scene as the editor has it: the layout (where `reset` puts everything, not
    /// where a running car is now), the zones, the unknown objects and the sun.
    pub fn capture(sim: &CarSim, sun: Sun) -> Self {
        let layout = sim.layout();
        let passive = &sim.world().passive;
        let cars = layout.cars.iter().map(|c| SceneCar {
            car_type: c.car_type,
            number: c.number,
            pose: c.pose,
            launch: c.launch,
        });
        let obstacles = layout.obstacles.iter().map(|o| SceneObstacle {
            kind: o.kind,
            number: o.number,
            pose: o.pose,
        });
        Self {
            cars: cars.collect(),
            driven: layout.driven_index(),
            obstacles: obstacles.collect(),
            zones: passive.zones.iter().map(|(_, zone)| zone.clone()).collect(),
            unknown: passive.unknown.clone(),
            sun,
        }
    }

    /// The scene as a level: the cars, then the obstacles.
    pub fn to_level(&self) -> Level {
        let cars = self.cars.iter().enumerate().map(|(index, c)| LevelObject {
            kind: car_objects::car_kind(),
            number: c.number,
            pose: c.pose,
            values: car_objects::car_values(c.car_type, index == self.driven, c.launch),
        });
        let obstacles = self.obstacles.iter().map(|o| LevelObject {
            kind: car_objects::kind_of(o.kind),
            number: o.number,
            pose: o.pose,
            values: Default::default(),
        });
        Level {
            objects: cars.chain(obstacles).collect(),
            unknown: self.unknown.clone(),
            zones: self.zones.clone(),
            sun: self.sun,
        }
    }

    /// The type of the driven car.
    pub fn driven_type(&self) -> CarType {
        self.cars
            .get(self.driven)
            .map_or_else(CarType::default, |c| c.car_type)
    }

    /// Puts the scene into `sim` (undamaged cars at rest, new ids); the sun is for the
    /// caller. The cars are built from the assets `sim` has for their types (see
    /// `car_model::CarLibrary::provide`).
    pub fn apply(&self, sim: &mut CarSim) {
        sim.load(
            self.cars
                .iter()
                .map(|c| (c.car_type, c.number, c.pose, c.launch)),
            self.driven,
            self.obstacles.iter().map(|o| (o.kind, o.number, o.pose)),
        );
        sim.world_mut()
            .load_passive(&self.zones, self.unknown.clone());
    }

    /// Starts the scene as Enter would: the layout, then every car's launch. Used for
    /// `--scene`, in the window and headless alike.
    pub fn start(&self, sim: &mut CarSim) {
        self.apply(sim);
        sim.launch_all();
    }

    /// The text of the level file (`Level::to_json`).
    pub fn to_json(&self) -> Result<String, LevelError> {
        self.to_level().to_json()
    }

    /// Reads and checks file text of any version.
    pub fn from_json(text: &str) -> Result<Self, LevelError> {
        Level::from_json(text, &CATALOG).map(Self::from)
    }
}

/// Reads and checks a level file.
pub fn load_file(path: &Path) -> Result<SceneData, LevelError> {
    level::load_file(path, &CATALOG).map(SceneData::from)
}

/// Writes a level file (`level::save_file`).
pub fn save_file(path: &Path, scene: &SceneData) -> Result<(), LevelError> {
    level::save_file(path, &scene.to_level(), &CATALOG)
}

// ---------------------------------------------------------------------------------------
// The editor's file panel.

/// A line for the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// The scene as last loaded or saved, to tell unsaved changes.
#[derive(Clone, Debug, PartialEq)]
struct Baseline {
    layout: Layout,
    passive: Passive,
    sun: Sun,
}

impl Baseline {
    fn of(sim: &CarSim, sun: Sun) -> Self {
        Self {
            layout: sim.layout().clone(),
            passive: sim.world().passive.clone(),
            sun,
        }
    }
}

/// State of the editor's file panel: the name field, the last result, and what is needed
/// to protect work (replacing another file needs a second Save; unsaved changes are
/// shown; Load can be undone, see `Editor::load_scene`). No UI types.
#[derive(Debug)]
pub struct SceneFiles {
    dir: Option<PathBuf>,
    /// The text of the name field.
    pub name: String,
    message: Option<Message>,
    /// The file that Save replaces without asking: the one last loaded or saved here.
    current: Option<String>,
    /// An existing file that Save asked about once; the next Save replaces it.
    confirm: Option<String>,
    baseline: Baseline,
    /// The scenes as `refresh_list` last found them, or why it could not.
    listed: Result<Vec<String>, String>,
}

impl SceneFiles {
    /// The panel for a scene that started as `sim` and `sun` show it, with files
    /// in `dir`. `started_from` is the file given with `--scene`: its name fills the
    /// field, and if it is in `dir`, Save may replace it without asking.
    pub fn new(dir: Option<PathBuf>, started_from: Option<&Path>, sim: &CarSim, sun: Sun) -> Self {
        let name = started_from
            .and_then(Path::file_stem)
            .and_then(|stem| stem.to_str())
            .and_then(|stem| level::plain_name(stem).ok())
            .map(str::to_string);
        let current = match (&dir, started_from, &name) {
            (Some(dir), Some(path), Some(name)) => {
                let given = fs::canonicalize(path).ok();
                let in_dir = fs::canonicalize(dir.join(format!("{name}.json"))).ok();
                (given.is_some() && given == in_dir).then(|| name.clone())
            }
            _ => None,
        };
        Self {
            dir,
            name: name.unwrap_or_else(|| "untitled".to_string()),
            message: None,
            current,
            confirm: None,
            baseline: Baseline::of(sim, sun),
            listed: Ok(Vec::new()),
        }
    }

    /// Looks up which scenes are saved; for when the list is about to be shown.
    pub fn refresh_list(&mut self) {
        self.listed = self
            .dir
            .as_deref()
            .ok_or(LevelError::NoLevelsDir)
            .and_then(level::list_levels)
            .map_err(|error| {
                eprintln!("error: cannot list the scenes: {error}");
                error.to_string()
            });
    }

    /// The names found by the last `refresh_list`, or why there are none to show.
    pub fn listed(&self) -> Result<&[String], &str> {
        self.listed.as_deref().map_err(String::as_str)
    }

    /// The name of the scene last loaded or saved here.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }

    /// The sun of the scene as last loaded or saved; at the start, the one to show.
    pub fn baseline_sun(&self) -> Sun {
        self.baseline.sun
    }

    /// Whether the scene differs from how it was last loaded or saved (or started).
    pub fn unsaved(&self, sim: &CarSim, sun: Sun) -> bool {
        self.baseline.layout != *sim.layout()
            || self.baseline.passive != sim.world().passive
            || self.baseline.sun != sun
    }

    fn report(&mut self, text: String, error: bool) {
        if error {
            eprintln!("error: {text}");
        } else {
            eprintln!("info: {text}");
        }
        self.message = Some(Message { text, error });
    }

    /// The plain name and the path of the scene file `typed` points at.
    fn path_of(&self, typed: &str) -> Result<(String, PathBuf), LevelError> {
        let name = level::plain_name(typed)?.to_string();
        let dir = self.dir.as_ref().ok_or(LevelError::NoLevelsDir)?;
        let path = dir.join(format!("{name}.json"));
        Ok((name, path))
    }

    /// Saves the scene under the name in the field. An existing file other than the one
    /// last loaded or saved here is only replaced by a second Save.
    pub fn save(&mut self, sim: &CarSim, sun: Sun) {
        let (name, path) = match self.path_of(&self.name) {
            Ok(target) => target,
            Err(error) => return self.report(format!("cannot save: {error}"), true),
        };
        let shown = format!("{DIR_NAME}/{name}.json");
        let asked = self.confirm.take();
        if path.exists() && self.current.as_ref() != Some(&name) && asked.as_ref() != Some(&name) {
            self.confirm = Some(name);
            return self.report(
                format!("{shown} already exists: Save again to replace it"),
                true,
            );
        }
        let scene = SceneData::capture(sim, sun);
        let saved = self
            .dir
            .as_ref()
            .ok_or(LevelError::NoLevelsDir)
            .and_then(|dir| {
                fs::create_dir_all(dir).map_err(level::io_error("cannot create the directory"))
            })
            .and_then(|()| save_file(&path, &scene));
        match saved {
            Ok(()) => {
                self.current = Some(name);
                self.baseline = Baseline::of(sim, sun);
                self.report(format!("saved {shown}"), false);
            }
            Err(error) => self.report(format!("cannot save {shown}: {error}"), true),
        }
    }

    /// Loads the scene `name` and puts the name into the field; on any error both stay as
    /// they are. Loading is one undo step (layout, launch and sun).
    pub fn load(&mut self, name: &str, sim: &mut CarSim, editor: &mut Editor, sun: &mut Sun) {
        self.confirm = None;
        let (name, path) = match self.path_of(name) {
            Ok(target) => target,
            Err(error) => return self.report(format!("cannot load: {error}"), true),
        };
        let shown = format!("{DIR_NAME}/{name}.json");
        match load_file(&path) {
            Ok(scene) => {
                let unsaved = self.unsaved(sim, *sun);
                editor.load_scene(sim, &scene, sun);
                self.name.clone_from(&name);
                self.current = Some(name);
                self.baseline = Baseline::of(sim, *sun);
                let hint = if unsaved {
                    " (Ctrl+Z brings back the unsaved scene)"
                } else {
                    ""
                };
                let warning = scene.unknown.warning();
                let warning = warning.map_or_else(String::new, |text| format!("; {text}"));
                self.report(format!("loaded {shown}{hint}{warning}"), false);
            }
            Err(error) => self.report(format!("cannot load {shown}: {error}"), true),
        }
    }
}
#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use glam::{Quat, Vec3};

    use super::*;
    use crate::car::launch::Direction;
    use crate::car::{self, CAR_REST_HEIGHT, DEFAULT_CAR, MAX_CARS, MAX_OBSTACLES};
    use crate::editor::{Command, Object};
    use crate::level::{MAX_FILE_BYTES, list_levels};
    use crate::vehicle::CarInput;

    /// A fresh, empty directory for one test.
    fn temp_dir(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arngine-scene-test-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn default_scene() -> SceneData {
        let sim = CarSim::new();
        SceneData::capture(&sim, Sun::default())
    }

    /// A scene with values that are not round decimals.
    fn edited_scene() -> SceneData {
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        editor.select(Some(Object::Car(DEFAULT_CAR)));
        editor.set_position(&mut sim, Vec3::new(12.345_678, 3.3, -7.1));
        editor.set_car_angles(&mut sim, [33.3, -12.7, 101.1]);
        editor.add(
            &mut sim,
            ObstacleKind::Pillar,
            Vec3::new(-40.123, 0.0, 17.77),
        );
        editor.command(&mut sim, Command::YawLeft);
        editor.add(&mut sim, ObstacleKind::Wall, Vec3::new(60.5, 0.0, -0.1));
        editor.add(&mut sim, ObstacleKind::Ramp, Vec3::new(20.0, 0.0, 5.0));
        editor.set_speed_kmh(&mut sim, 77);
        editor.set_direction(&mut sim, Direction::Left);
        editor.set_spin_dps(&mut sim, [-90, 45, 0]);
        let mut sun = Sun::default();
        sun.set_angles(123.456, 17.3);
        SceneData::capture(&sim, sun)
    }

    #[test]
    fn a_ramp_and_a_launch_spin_are_saved_and_checked() {
        let text = edited_scene().to_json().expect("serializes");
        assert!(text.contains("\"kind\": \"ramp\"") && text.contains("\"spin_dps\": [-90, 45, 0]"));
        let fast = text.replace("[-90, 45, 0]", "[-90, 45, 721]");
        assert!(matches!(
            SceneData::from_json(&fast),
            Err(LevelError::OutOfRange { .. })
        ));
    }

    fn assert_bits_equal(a: &SceneData, b: &SceneData) {
        let bits = |pose: Pose| {
            pose.position
                .to_array()
                .into_iter()
                .chain(pose.rotation.to_array())
                .map(f32::to_bits)
                .collect::<Vec<_>>()
        };
        assert_eq!(a.cars.len(), b.cars.len());
        for (x, y) in a.cars.iter().zip(&b.cars) {
            assert_eq!(bits(x.pose), bits(y.pose));
        }
        assert_eq!(a.obstacles.len(), b.obstacles.len());
        for (x, y) in a.obstacles.iter().zip(&b.obstacles) {
            assert_eq!(bits(x.pose), bits(y.pose));
        }
        assert_eq!(a, b);
    }

    #[test]
    fn scenes_round_trip_bit_for_bit() {
        for scene in [default_scene(), edited_scene()] {
            let text = scene.to_json().expect("serializes");
            let back = SceneData::from_json(&text).expect("loads");
            assert_bits_equal(&scene, &back);
            assert_eq!(back.to_json().expect("serializes"), text);
        }
    }

    #[test]
    fn the_file_is_readable() {
        let text = default_scene().to_json().expect("serializes");
        let expected = r#"{
  "version": 3,
  "sun": null,
  "objects": [
    {
      "kind": "cars.car",
      "number": 1,
      "position": [50.0, 0.845, 0.0],
      "rotation": [0.0, 1.0, 0.0, 0.0],
      "properties": {
        "type": "sedan",
        "driven": true,
        "speed_kmh": 0,
        "direction": "forward",
        "spin_dps": [0, 0, 0]
      }
    },
    {
      "kind": "wall",
      "number": 1,
      "position": [-0.5, 1.5, 0.0],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    },
    {
      "kind": "pillar",
      "number": 1,
      "position": [3.0, 2.0, -4.5],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    }
  ],
  "zones": []
}
"#;
        assert_eq!(text, expected);
    }

    #[test]
    fn a_loaded_default_scene_runs_like_the_default_scene() {
        let text = default_scene().to_json().expect("serializes");
        let scene = SceneData::from_json(&text).expect("loads");
        let mut original = CarSim::new();
        let mut loaded = CarSim::new();
        // Disturb it first, so that loading has to restore everything.
        loaded.add_obstacle(
            ObstacleKind::Wall,
            Pose {
                position: Vec3::new(20.0, 1.5, 0.0),
                rotation: Quat::IDENTITY,
            },
        );
        for tick in 0..200 {
            loaded.step(car::scripted_input(tick));
        }
        scene.start(&mut loaded);
        assert_eq!(loaded.state_hash(), original.state_hash());
        for tick in 0..1000 {
            original.step(car::scripted_input(tick));
            loaded.step(car::scripted_input(tick));
        }
        assert_eq!(loaded.state_hash(), original.state_hash());
    }

    #[test]
    fn an_edited_scene_runs_the_same_after_a_round_trip() {
        let scene = edited_scene();
        let back = SceneData::from_json(&scene.to_json().expect("serializes")).expect("loads");
        let (mut a, mut b) = (CarSim::new(), CarSim::new());
        scene.start(&mut a);
        back.start(&mut b);
        assert!(a.car_velocity().0.length() > 20.0, "launched");
        for _ in 0..300 {
            a.step(CarInput::default());
            b.step(CarInput::default());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        // The default wall and pillar, and the added pillar, wall and ramp.
        assert_eq!(b.layout().obstacles.len(), 5);
    }

    /// The default scene's text with one replacement, which must apply.
    fn edited(from: &str, to: &str) -> String {
        let text = default_scene().to_json().expect("serializes");
        assert!(text.contains(from), "{from}");
        text.replacen(from, to, 1)
    }

    fn error_of(text: &str) -> LevelError {
        match SceneData::from_json(text) {
            Ok(scene) => panic!("accepted: {scene:?}"),
            Err(error) => error,
        }
    }

    fn crossover_scene() -> SceneData {
        let mut scene = edited_scene();
        scene.cars[0].car_type = CarType::Crossover;
        scene
    }

    /// Two cars, the second driven.
    fn two_car_scene() -> SceneData {
        let mut scene = edited_scene();
        scene.cars.push(SceneCar {
            car_type: CarType::Crossover,
            number: 3,
            pose: Pose {
                // Clear of the ground, so that no rounding of the turn can lift it.
                position: Vec3::new(20.0, CAR_REST_HEIGHT + 0.1, 12.0),
                rotation: Quat::from_rotation_y(0.7),
            },
            launch: Launch {
                speed_kmh: 30,
                direction: Direction::Back,
                spin_dps: [0; 3],
            },
        });
        scene.driven = 1;
        scene
    }

    /// A version-1 file with this car object.
    fn version_1(car: &str) -> String {
        format!(
            "{{\"version\": 1, \"car\": {{{car}\"position\": [50.0, 0.845, 0.0], \
             \"rotation\": [0.0, 1.0, 0.0, 0.0]}}, \
             \"launch\": {{\"speed_kmh\": 40, \"direction\": \"left\"}}, \"obstacles\": []}}"
        )
    }

    #[test]
    fn a_crossover_scene_round_trips_bit_for_bit() {
        let scene = crossover_scene();
        let text = scene.to_json().expect("serializes");
        let back = SceneData::from_json(&text).expect("loads");
        assert_eq!(back.driven_type(), CarType::Crossover);
        assert_bits_equal(&scene, &back);
        assert_eq!(back.to_json().expect("serializes"), text);
        // The layout of a sim built from it, and the scene captured from that, keep the type.
        let mut sim = CarSim::for_type(CarType::Crossover, None);
        back.apply(&mut sim);
        assert_eq!(sim.car_type(), CarType::Crossover);
        assert_eq!(SceneData::capture(&sim, back.sun), back);
    }

    #[test]
    fn a_scene_of_two_cars_round_trips_and_loads() {
        let scene = two_car_scene();
        let text = scene.to_json().expect("serializes");
        assert_eq!(text.matches("\"driven\": true").count(), 1, "{text}");
        let back = SceneData::from_json(&text).expect("loads");
        assert_bits_equal(&scene, &back);
        assert_eq!(back.to_json().expect("serializes"), text);
        let mut sim = CarSim::new();
        back.apply(&mut sim);
        assert_eq!((sim.car_count(), sim.driven_index()), (2, 1));
        assert_eq!(sim.car_name(1), "crossover 3");
        assert_eq!(SceneData::capture(&sim, back.sun), back);
    }

    #[test]
    fn a_version_1_file_is_one_driven_car() {
        for (car, car_type) in [
            ("", CarType::Sedan),
            ("\"type\": \"sedan\", ", CarType::Sedan),
            ("\"type\": \"crossover\", ", CarType::Crossover),
        ] {
            let scene = SceneData::from_json(&version_1(car)).expect("loads");
            assert_eq!((scene.cars.len(), scene.driven), (1, 0));
            assert_eq!(
                (scene.cars[0].car_type, scene.cars[0].number),
                (car_type, 1)
            );
            let launch = scene.cars[0].launch;
            assert_eq!((launch.speed_kmh, launch.direction), (40, Direction::Left));
        }
        for bad in ["suv", "Sedan", "", "crossover "] {
            let text = version_1(&format!("\"type\": \"{bad}\", "));
            let message = match error_of(&text) {
                error @ LevelError::Unknown { .. } => error.to_string(),
                other => panic!("{bad:?}: {other}"),
            };
            assert!(
                message.contains(&format!("\"{bad}\"")) && message.contains("sedan, crossover"),
                "{message}"
            );
        }
        assert!(matches!(
            error_of(&version_1("\"type\": 3, ")),
            LevelError::Json(_)
        ));
    }

    /// A version-2 file of a sedan 1 and a crossover 3, with these values of the latter.
    fn version_2(driven: &str, car_type: &str, number: i32, launch: &str) -> String {
        format!(
            r#"{{"version": 2, "cars": [
                {{"type": "sedan", "number": 1, "position": [50.0, 0.845, 0.0],
                  "rotation": [0.0, 1.0, 0.0, 0.0],
                  "launch": {{"speed_kmh": 0, "direction": "forward"}}}},
                {{"type": "{car_type}", "number": {number}, "position": [20.0, 0.845, 12.0],
                  "rotation": [0.0, 0.0, 0.0, 1.0], "launch": {{{launch}}}}}],
              "driven": "{driven}", "sun": {{"azimuth_deg": 10.0, "elevation_deg": 20.0}},
              "obstacles": [{{"kind": "low-block", "number": 7, "position": [1.0, 0.175, 2.0],
                              "rotation": [0.0, 0.0, 0.0, 1.0]}}]}}"#
        )
    }

    const LAUNCH: &str = r#""speed_kmh": 30, "direction": "back", "spin_dps": [1, 2, 3]"#;

    #[test]
    fn a_version_2_file_says_the_same_in_version_3() {
        let text = version_2("crossover 3", "crossover", 3, LAUNCH);
        let scene = SceneData::from_json(&text).expect("loads");
        assert_eq!((scene.cars.len(), scene.driven), (2, 1));
        assert_eq!(scene.sun.custom_angles(), Some((10.0, 20.0)));
        let car = scene.cars[1];
        assert_eq!((car.car_type, car.number), (CarType::Crossover, 3));
        let launch = Launch {
            speed_kmh: 30,
            direction: Direction::Back,
            spin_dps: [1, 2, 3],
        };
        assert_eq!(car.launch, launch);
        assert_eq!(scene.obstacles[0].kind, ObstacleKind::LowBlock);
        assert_eq!(scene.obstacles[0].number, 7);
        assert!(scene.zones.is_empty() && scene.unknown.is_empty());
        let resaved = scene.to_json().expect("serializes");
        assert!(resaved.contains("\"version\": 3"), "{resaved}");
        assert_bits_equal(&SceneData::from_json(&resaved).expect("loads"), &scene);
    }

    #[test]
    fn a_bad_version_2_file_is_rejected() {
        for (driven, car_type, number, launch, says) in [
            (
                "sedan 3",
                "crossover",
                3,
                LAUNCH,
                "no car named \"sedan 3\"",
            ),
            ("sedan 1", "truck", 3, LAUNCH, "\"truck\""),
            ("sedan 1", "crossover", 0, LAUNCH, "crossover 0: the number"),
            ("sedan 1", "crossover", -1, LAUNCH, "line"),
            ("sedan 1", "sedan", 1, LAUNCH, "two named sedan 1"),
            (
                "sedan 1",
                "crossover",
                3,
                r#""speed_kmh": 200, "direction": "back""#,
                "speed_kmh 200",
            ),
            (
                "sedan 1",
                "crossover",
                3,
                r#""speed_kmh": 4000000000, "direction": "back""#,
                "speed_kmh",
            ),
            (
                "sedan 1",
                "crossover",
                3,
                r#""speed_kmh": 2, "direction": "up""#,
                "line",
            ),
        ] {
            let error = error_of(&version_2(driven, car_type, number, launch)).to_string();
            assert!(error.contains(says), "{error}");
        }
        let long = error_of(&version_2(&"x".repeat(10_000), "crossover", 3, LAUNCH));
        assert!(long.to_string().len() < 100);
        // Without a car nothing can be driven: the count says it.
        let none = r#"{"version": 2, "cars": [], "driven": "", "obstacles": []}"#;
        assert!(matches!(error_of(none), LevelError::Count { count: 0, .. }));
    }

    #[test]
    fn the_cars_of_a_file_are_checked() {
        let text = two_car_scene().to_json().expect("serializes");
        let with = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        };
        // No car is driven, or both are.
        let error = error_of(&with("\"driven\": true,", ""));
        assert_eq!(error.to_string(), "driven: no cars.car has it");
        let both = with(
            "\"type\": \"sedan\",",
            "\"type\": \"sedan\", \"driven\": true,",
        );
        let error = error_of(&both).to_string();
        assert_eq!(error, "driven: both sedan 1 and crossover 3 have it");
        assert!(matches!(
            error_of(&with("\"type\": \"crossover\"", "\"type\": \"truck\"")),
            LevelError::Unknown { .. }
        ));
        assert!(matches!(
            error_of(&with("\"number\": 3", "\"number\": 0")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&with("\"speed_kmh\": 30", "\"speed_kmh\": 200")),
            LevelError::OutOfRange { .. }
        ));
        let mut scene = two_car_scene();
        scene.cars[1].car_type = scene.cars[0].car_type;
        scene.cars[1].number = scene.cars[0].number;
        let twins = scene.to_json().expect("serializes");
        assert!(matches!(error_of(&twins), LevelError::Duplicate { .. }));
        // One to `MAX_CARS` cars.
        let car = scene.cars[0];
        scene.cars = (1..=MAX_CARS as u32 + 1)
            .map(|number| SceneCar { number, ..car })
            .collect();
        scene.driven = 0;
        assert!(matches!(
            error_of(&scene.to_json().expect("serializes")),
            LevelError::Count { count: 5, .. }
        ));
        scene.cars.clear();
        assert!(matches!(
            error_of(&scene.to_json().expect("serializes")),
            LevelError::Count { count: 0, .. }
        ));
    }

    #[test]
    fn the_pose_is_checked_against_the_bounds_of_the_type() {
        // A car upside down 0.7 m up: its sedan roof is 0.65 m, its crossover roof 0.85 m.
        let upside_down = "[0.0, 0.0, 1.0, 0.0]";
        let text = edited("[0.0, 1.0, 0.0, 0.0]", upside_down)
            .replace("[50.0, 0.845, 0.0]", "[50.0, 0.7, 0.0]");
        assert!(SceneData::from_json(&text).is_ok());
        let crossover = text.replace("\"type\": \"sedan\"", "\"type\": \"crossover\"");
        let message = error_of(&crossover).to_string();
        assert!(
            message.starts_with("crossover 1: position (50, 0.7, 0)"),
            "{message}"
        );
        let higher = crossover.replace("[50.0, 0.7, 0.0]", "[50.0, 0.86, 0.0]");
        assert!(SceneData::from_json(&higher).is_ok());
    }

    /// A scene with a zone and an object that the car scene does not know.
    fn scene_with_extras() -> SceneData {
        let text = edited(
            "\"zones\": []",
            r#""zones": [{"name": "finish", "shape": "box", "half_extents": [1, 1, 1],
                "position": [50.0, 1.0, 0.0], "rotation": [0, 0, 0, 1]}]"#,
        );
        let cone = r#""objects": [{"kind": "traffic.cone", "size": [1, 2]},"#;
        let scene = SceneData::from_json(&text.replacen("\"objects\": [", cone, 1));
        scene.expect("loads")
    }

    #[test]
    fn zones_and_unknown_objects_are_saved_and_change_no_run() {
        let scene = scene_with_extras();
        assert_eq!((scene.zones.len(), scene.unknown.len()), (1, 1));
        let (mut plain, mut sim) = (CarSim::new(), CarSim::new());
        scene.start(&mut sim);
        let zone = |sim: &CarSim| sim.world().passive.zones.named("finish").cloned();
        // For whoever asks, the car stands in it.
        let car = sim.car_pose().position;
        assert!(zone(&sim).is_some_and(|zone| zone.contains(car)));
        for tick in 0..300 {
            plain.step(car::scripted_input(tick));
            sim.step(car::scripted_input(tick));
        }
        assert_eq!(sim.state_hash(), plain.state_hash());
        sim.reset();
        assert!(zone(&sim).is_some(), "kept by a reset");
        let captured = SceneData::capture(&sim, scene.sun);
        assert_bits_equal(&captured, &scene);
        let text = captured.to_json().expect("serializes");
        assert_eq!(SceneData::from_json(&text).expect("loads"), scene);
        assert!(text.contains("traffic.cone"), "{text}");
        sim.restore_default();
        assert!(zone(&sim).is_none());
    }

    #[test]
    fn the_panel_keeps_zones_and_unknown_objects_through_load_and_undo() {
        let dir = temp_dir("extras");
        let scene = scene_with_extras();
        save_file(&dir.join("extras.json"), &scene).expect("saves");
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        let mut sun = Sun::default();
        let mut files = SceneFiles::new(Some(dir.clone()), None, &sim, sun);
        files.load("extras", &mut sim, &mut editor, &mut sun);
        let message = files.message().map(|m| m.text.clone()).unwrap_or_default();
        assert!(message.contains("traffic.cone"), "{message}");
        assert!(!files.unsaved(&sim, sun));
        let extras = sim.world().passive.clone();
        assert_eq!((extras.zones.len(), extras.unknown.len()), (1, 1));
        editor.restore_default(&mut sim);
        assert!(sim.world().passive.zones.is_empty() && files.unsaved(&sim, sun));
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.world().passive, extras);
        editor.undo(&mut sim, &mut sun);
        assert!(sim.world().passive.zones.is_empty());
        editor.redo(&mut sim, &mut sun);
        assert_eq!(sim.world().passive, extras);
        files.save(&sim, sun);
        let saved = load_file(&dir.join("extras.json")).expect("loads");
        assert_bits_equal(&saved, &scene);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Every scene of the repository, whatever its version, says the same after it was saved.
    #[test]
    fn the_scenes_of_the_repository_are_the_same_when_saved_again() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
        let mut count = 0;
        for entry in fs::read_dir(&dir).expect("scenes directory") {
            let path = entry.expect("entry").path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let scene = load_file(&path).expect("loads");
            let text = scene.to_json().expect("serializes");
            assert!(text.contains("\"version\": 3"), "{}", path.display());
            let back = SceneData::from_json(&text).expect("loads again");
            assert_bits_equal(&back, &scene);
            assert_eq!(back.to_json().expect("serializes"), text);
            count += 1;
        }
        assert!(count >= 11, "{count} scenes");
    }

    /// The scenes that were version 1 say the same as their old text (copied from commit
    /// 1682640).
    #[test]
    fn the_rewritten_scenes_say_what_their_version_1_text_said() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
        for (name, old) in VERSION_1_SCENES {
            let old = SceneData::from_json(old).expect("version 1 loads");
            let new = load_file(&dir.join(format!("{name}.json"))).expect("loads");
            assert_bits_equal(&old, &new);
        }
    }

    #[test]
    fn each_kind_of_bad_file_is_rejected() {
        assert!(matches!(error_of("not json"), LevelError::Json(_)));
        assert!(matches!(error_of("{}"), LevelError::Json(_)));
        assert!(matches!(
            error_of(&edited("\"version\": 3", "\"version\": 4")),
            LevelError::UnsupportedVersion(4)
        ));
        assert!(matches!(
            error_of(&edited("\"version\": 3", "\"version\": 3, \"extra\": 0")),
            LevelError::Json(_)
        ));
        assert!(matches!(
            error_of(&edited("\"speed_kmh\": 0", "\"speed_kmh\": 151")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"speed_kmh\": 0", "\"speed_kmh\": -5")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"forward\"", "\"sideways\"")),
            LevelError::Unknown { .. }
        ));
        // JSON has no NaN or infinity; numbers too large for f32 are parse errors.
        for big in ["1e39", "1e300", "1e400"] {
            let text = edited("[50.0, 0.845, 0.0]", &format!("[{big}, 0.845, 0.0]"));
            let error = error_of(&text);
            assert!(error.to_string().contains("out of range"), "{error}");
        }
        assert!(matches!(
            error_of(&edited("[0.0, 1.0, 0.0, 0.0]", "[0.0, 0.0, 0.0, 0.0]")),
            LevelError::ZeroRotation { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[150.0, 0.845, 0.0]")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 0.5, 0.0]")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 25.0, 0.0]")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"number\": 1", "\"number\": 0")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"number\": 1", "\"number\": 10000")),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"sun\": null",
                "\"sun\": {\"azimuth_deg\": 10.0, \"elevation_deg\": 2.0}"
            )),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"sun\": null",
                "\"sun\": {\"azimuth_deg\": -0.5, \"elevation_deg\": 20.0}"
            )),
            LevelError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"wall\",\n      \"number\": 1",
                "\"wall\",\n      \"number\": 0"
            )),
            LevelError::OutOfRange { .. }
        ));
        // Two walls named "wall 1".
        let text = edited("\"kind\": \"pillar\"", "\"kind\": \"wall\"");
        assert!(matches!(error_of(&text), LevelError::Duplicate { .. }));
        // Errors say what is wrong and where.
        let message = error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 0.845, -97.0]")).to_string();
        assert!(
            message.starts_with("sedan 1: position (50, 0.845, -97)"),
            "{message}"
        );
        assert!(message.contains("from -96 to 96 m"), "{message}");
        let message = error_of(&edited("\"version\": 3", "\"version\": 3,,")).to_string();
        assert!(message.contains("line 2"), "{message}");
    }

    #[test]
    fn more_than_32_obstacles_are_rejected() {
        let mut scene = default_scene();
        let pillar = scene.obstacles[1];
        let obstacle = |number| SceneObstacle { number, ..pillar };
        scene.obstacles = (1..=MAX_OBSTACLES as u32).map(obstacle).collect();
        let text = scene.to_json().expect("serializes");
        assert_eq!(
            SceneData::from_json(&text)
                .expect("32 load")
                .obstacles
                .len(),
            32
        );
        scene.obstacles.push(obstacle(MAX_OBSTACLES as u32 + 1));
        let text = scene.to_json().expect("serializes");
        assert!(matches!(
            error_of(&text),
            LevelError::Count { count: 33, .. }
        ));
    }

    #[test]
    fn hand_written_values_are_tidied_within_the_tolerance() {
        // A quarter turn written with four decimals, a pillar 0.5 mm in the ground, a byte
        // order mark, no sun field.
        let text = format!(
            "\u{feff}{}",
            edited("[0.0, 1.0, 0.0, 0.0]", "[0.0, 0.7071, 0.0, 0.7071]")
                .replace("[3.0, 2.0, -4.5]", "[3.0, 1.9995, -4.5]")
                .replace("  \"sun\": null,\n", "")
        );
        let scene = SceneData::from_json(&text).expect("loads");
        assert!((scene.cars[0].pose.rotation.length() - 1.0).abs() < 1e-6);
        assert!(
            scene.cars[0]
                .pose
                .rotation
                .angle_between(Quat::from_rotation_y(PI * 0.5))
                < 1e-3
        );
        assert_eq!(scene.obstacles[1].pose.position.y, 2.0);
        assert_eq!(scene.sun, Sun::default());
        assert!((scene.cars[0].pose.position.y - CAR_REST_HEIGHT).abs() < 1e-4);
    }

    #[test]
    fn saving_replaces_atomically_and_a_failed_save_keeps_the_file() {
        let dir = temp_dir("save");
        let path = dir.join("a.json");
        save_file(&path, &default_scene()).expect("saves");
        let first = fs::read_to_string(&path).expect("reads");
        save_file(&path, &edited_scene()).expect("saves again");
        assert_eq!(load_file(&path).expect("loads"), edited_scene());
        assert!(!dir.join("a.json.tmp").exists());
        // The temporary file cannot be created (a directory has its name): the old file
        // stays.
        fs::write(&path, &first).expect("writes");
        fs::create_dir(dir.join("a.json.tmp")).expect("blocks");
        assert!(save_file(&path, &edited_scene()).is_err());
        assert_eq!(fs::read_to_string(&path).expect("reads"), first);
        // Missing, broken and huge files are errors.
        assert!(matches!(
            load_file(&dir.join("missing.json")),
            Err(LevelError::Io { .. })
        ));
        fs::write(dir.join("broken.json"), "{\"version\": 1, ").expect("writes");
        assert!(matches!(
            load_file(&dir.join("broken.json")),
            Err(LevelError::Json(_))
        ));
        fs::write(
            dir.join("huge.json"),
            vec![b' '; MAX_FILE_BYTES as usize + 1],
        )
        .expect("w");
        assert!(matches!(
            load_file(&dir.join("huge.json")),
            Err(LevelError::TooLarge)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_panel_saves_loads_asks_before_replacing_and_load_can_be_undone() {
        let dir = temp_dir("panel");
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        let mut sun = Sun::default();
        let mut files = SceneFiles::new(Some(dir.clone()), None, &sim, sun);
        assert_eq!(files.name, "untitled");
        assert!(!files.unsaved(&sim, sun));
        files.name = "../evil".to_string();
        files.save(&sim, sun);
        assert!(files.message().is_some_and(|m| m.error));
        files.name = "first".to_string();
        files.save(&sim, sun);
        assert!(
            files.message().is_some_and(|m| !m.error),
            "{:?}",
            files.message()
        );
        let saved = SceneData::capture(&sim, sun);
        // Change everything, then load: the saved scene is back, and one undo brings
        // the changes back.
        editor.add(&mut sim, ObstacleKind::Wall, Vec3::new(30.0, 0.0, 30.0));
        editor.set_speed_kmh(&mut sim, 40);
        sun.set_angles(200.0, 30.0);
        assert!(files.unsaved(&sim, sun));
        let changed = SceneData::capture(&sim, sun);
        files.load("first", &mut sim, &mut editor, &mut sun);
        let message = files.message().map(|m| m.text.clone()).unwrap_or_default();
        assert!(message.contains("Ctrl+Z"), "{message}");
        let now = SceneData::capture;
        assert_eq!(now(&sim, sun), saved);
        assert!(!files.unsaved(&sim, sun));
        editor.undo(&mut sim, &mut sun);
        assert_eq!(now(&sim, sun), changed);
        assert!(files.unsaved(&sim, sun));
        editor.redo(&mut sim, &mut sun);
        assert_eq!(now(&sim, sun), saved);
        // Saving under another existing name asks first; saving the current file does not.
        files.name = "second".to_string();
        files.save(&sim, sun);
        files.name = "first".to_string();
        files.save(&sim, sun);
        assert!(files.message().is_some_and(|m| m.error), "asks");
        files.save(&sim, sun);
        assert!(files.message().is_some_and(|m| !m.error), "replaces");
        files.save(&sim, sun);
        assert!(files.message().is_some_and(|m| !m.error), "own file");
        files.name = "second".to_string();
        files.save(&sim, sun);
        assert!(files.message().is_some_and(|m| m.error), "asks again");
        // A broken or missing file changes nothing.
        fs::write(dir.join("broken.json"), "{").expect("writes");
        editor.add(&mut sim, ObstacleKind::Pillar, Vec3::new(-30.0, 0.0, 30.0));
        let before = now(&sim, sun);
        for name in ["broken", "missing", "a/b"] {
            files.load(name, &mut sim, &mut editor, &mut sun);
            assert!(files.message().is_some_and(|m| m.error), "{name}");
            assert_eq!(files.name, "second", "a failed load keeps the name");
            assert_eq!(now(&sim, sun), before, "{name}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_scene_list_holds_the_names_that_can_be_loaded() {
        let dir = temp_dir("list");
        assert_eq!(list_levels(&dir.join("missing")).expect("lists"), [""; 0]);
        for file in [
            "zebra.json",
            "Beta.json",
            "alpha.json",
            "half.json.tmp",
            "notes.txt",
            "two words.json",
            "twice.json.json",
            ".json",
        ] {
            fs::write(dir.join(file), "{").expect("writes");
        }
        fs::create_dir_all(dir.join("folder.json")).expect("creates");
        assert_eq!(
            list_levels(&dir).expect("lists"),
            ["alpha", "Beta", "zebra"]
        );
        // A file where the directory should be is an error, not a panic.
        assert!(list_levels(&dir.join("notes.txt")).is_err());
        let sim = CarSim::new();
        let mut files = SceneFiles::new(Some(dir.join("notes.txt")), None, &sim, Sun::default());
        files.refresh_list();
        assert!(files.listed().is_err());
        let mut nowhere = SceneFiles::new(None, None, &sim, Sun::default());
        nowhere.refresh_list();
        assert!(nowhere.listed().is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scene_given_at_start_fills_the_name() {
        let dir = temp_dir("start");
        let path = dir.join("crash.json");
        save_file(&path, &default_scene()).expect("saves");
        let sim = CarSim::new();
        let files = SceneFiles::new(Some(dir.clone()), Some(&path), &sim, Sun::default());
        assert_eq!(files.name, "crash");
        assert_eq!(files.current.as_deref(), Some("crash"));
        let elsewhere = SceneFiles::new(Some(dir.join("other")), Some(&path), &sim, Sun::default());
        assert_eq!(elsewhere.name, "crash");
        assert_eq!(elsewhere.current, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_kind_of_obstacle_is_saved_and_read_back() {
        let pose = |x: f32| Pose {
            position: Vec3::new(x, 2.5, 0.0),
            rotation: Quat::IDENTITY,
        };
        let mut scene = edited_scene();
        scene.obstacles = ObstacleKind::ALL
            .iter()
            .enumerate()
            .map(|(i, &kind)| SceneObstacle {
                kind,
                number: 1,
                pose: pose(i as f32 * 5.0),
            })
            .collect();
        let text = scene.to_json().expect("writes");
        for name in ["thin-pillar", "narrow-barrier", "low-block"] {
            assert!(text.contains(&format!("\"kind\": \"{name}\"")), "{text}");
        }
        assert_eq!(SceneData::from_json(&text).expect("reads"), scene);
    }

    #[test]
    fn the_shipped_default_scene_is_the_default_layout() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(DIR_NAME)
            .join("default.json");
        let shipped = load_file(&path).expect("scenes/default.json loads");
        assert_bits_equal(&shipped, &default_scene());
        // `--car --scene scenes/default.json --ticks 1000 --headless-hash` must print the
        // same hash as `--car` alone: the same run with the shipped model.
        let model = || {
            let model = crate::car_model::load(&crate::car_model::shipped(), CarType::Sedan)
                .expect("loads");
            std::sync::Arc::new(model)
        };
        let mut plain = CarSim::with_model(model());
        let mut loaded = CarSim::with_model(model());
        shipped.start(&mut loaded);
        for tick in 0..1000 {
            plain.step(car::scripted_input(tick));
            loaded.step(car::scripted_input(tick));
        }
        assert_eq!(loaded.state_hash(), plain.state_hash());
    }

    const VERSION_1_SCENES: [(&str, &str); 5] = [
        (
            "default",
            r#"{
  "version": 1,
  "car": {
    "position": [50.0, 0.845, 0.0],
    "rotation": [0.0, 1.0, 0.0, 0.0]
  },
  "launch": {
    "speed_kmh": 0,
    "direction": "forward"
  },
  "sun": null,
  "obstacles": [
    {
      "kind": "wall",
      "number": 1,
      "position": [-0.5, 1.5, 0.0],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    },
    {
      "kind": "pillar",
      "number": 1,
      "position": [3.0, 2.0, -4.5],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    }
  ]
}
"#,
        ),
        (
            "test-low-side",
            r#"{
  "version": 1,
  "car": {
    "position": [10.0, 0.845, 0.0],
    "rotation": [0.0, 0.0, 0.0, 1.0]
  },
  "launch": {
    "speed_kmh": 50,
    "direction": "right"
  },
  "sun": null,
  "obstacles": [
    {
      "kind": "low-block",
      "number": 1,
      "position": [10.0, 0.175, 2.0],
      "rotation": [0.0, 0.70710677, 0.0, 0.70710677]
    }
  ]
}
"#,
        ),
        (
            "test-offset-front",
            r#"{
  "version": 1,
  "car": {
    "position": [10.0, 0.845, 0.0],
    "rotation": [0.0, 0.0, 0.0, 1.0]
  },
  "launch": {
    "speed_kmh": 50,
    "direction": "forward"
  },
  "sun": null,
  "obstacles": [
    {
      "kind": "narrow-barrier",
      "number": 1,
      "position": [13.5, 0.5, 0.6],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    }
  ]
}
"#,
        ),
        (
            "test-thin-front",
            r#"{
  "version": 1,
  "car": {
    "position": [10.0, 0.845, 0.0],
    "rotation": [0.0, 0.0, 0.0, 1.0]
  },
  "launch": {
    "speed_kmh": 50,
    "direction": "forward"
  },
  "sun": null,
  "obstacles": [
    {
      "kind": "thin-pillar",
      "number": 1,
      "position": [13.5, 2.0, 0.0],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    }
  ]
}
"#,
        ),
        (
            "test-thin-side",
            r#"{
  "version": 1,
  "car": {
    "position": [10.0, 0.845, 0.0],
    "rotation": [0.0, 0.0, 0.0, 1.0]
  },
  "launch": {
    "speed_kmh": 50,
    "direction": "right"
  },
  "sun": null,
  "obstacles": [
    {
      "kind": "thin-pillar",
      "number": 1,
      "position": [10.0, 2.0, 2.5],
      "rotation": [0.0, 0.0, 0.0, 1.0]
    }
  ]
}
"#,
        ),
    ];
}
