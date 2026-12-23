//! Scene files of the car scene (spec section 3.12, editor stage 3): the layout, the launch
//! and the sun as human-readable JSON, and the state of the editor's file panel.
//!
//! The file format is its own set of types (`FileV2` and its parts), not the engine's
//! `Layout`, so that refactoring the engine does not silently change what is written. Ids
//! and physics handles are not in the file; cars and obstacles get new ids when it is
//! loaded. Version 2 is written; version 1 (one car) is still read.
//! Everything read is checked (`SceneData::from_json`): an unknown version, unknown or
//! missing fields, numbers that are not finite, no car or more than `MAX_CARS`, two cars
//! of one type with one number, a driven car that is not there, more than `MAX_OBSTACLES`
//! obstacles,
//! positions outside the editor's limits, rotations of zero length and other values out
//! of range are errors, never panics. A position at most `POSITION_TOLERANCE` outside the
//! limits is moved onto them (hand-rounded numbers); anything farther is rejected.
//!
//! Saving writes a temporary file next to the target and then renames it over the target,
//! so a failed save leaves an existing file as it was. Saved numbers are the shortest
//! decimals that read back to the same `f32`, so a saved scene loads bit for bit.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::assets;
use crate::base::Pose;
use crate::car::{CarSim, Layout, MAX_CARS, MAX_OBSTACLES, ObstacleKind};
use crate::car_type::CarType;
use crate::editor::{self, Direction, Editor, Launch};
use crate::sun::{self, Sun};

/// The version written into new files; version 1 can also be read.
pub const FORMAT_VERSION: u32 = 2;
/// The directory of scene files, next to `assets` (the repository root).
pub const DIR_NAME: &str = "scenes";
/// The longest file name the panel accepts, without `.json`.
pub const MAX_NAME_LEN: usize = 64;
/// Larger files are not read.
const MAX_FILE_BYTES: u64 = 1 << 20;
/// The numbers of cars and obstacles run from 1 to this.
pub const MAX_NUMBER: u32 = 9999;
/// At most this many characters of a string from a file are quoted in a message.
const QUOTED_CHARS: usize = 40;
/// A position this close (m) to the editor's limits is moved onto them; farther is an
/// error.
pub const POSITION_TOLERANCE: f32 = 1e-3;
/// A rotation whose squared length is this close to 1 is used as written, bit for bit;
/// others are normalized.
const UNIT_TOLERANCE: f64 = 1e-5;
/// A rotation shorter than this is an error.
const MIN_ROTATION_LENGTH: f64 = 1e-6;

// ---------------------------------------------------------------------------------------
// The file format, version 2. Change these types only together with `FORMAT_VERSION`.

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV2 {
    version: u32,
    cars: Vec<CarV2>,
    /// The name of the driven car, for example "sedan 1".
    driven: String,
    /// `null` (or left out) is the default light.
    #[serde(default)]
    sun: Option<SunV1>,
    obstacles: Vec<ObstacleV1>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CarV2 {
    /// The name of the car's type (`CarType::name`).
    #[serde(rename = "type")]
    car_type: String,
    /// Tells cars of one type apart, 1 to `MAX_NUMBER`, unique per type.
    number: u32,
    /// Metres; y is up, the ground is y = 0.
    position: [f32; 3],
    /// Unit quaternion x, y, z, w.
    rotation: [f32; 4],
    launch: LaunchV1,
}

// ---------------------------------------------------------------------------------------
// Version 1, which is only read: one car, with the launch beside it. The launch, the sun
// and the obstacles are as in version 2.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    /// Read by `VersionProbe` before this.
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchV1 {
    speed_kmh: u32,
    direction: DirectionV1,
    /// Degrees per second: pitch (nose up), roll (to the right), yaw (to the left). Left
    /// out when all are 0, so files without it read as before.
    #[serde(default, skip_serializing_if = "is_still")]
    spin_dps: [i32; 3],
}

fn is_still(spin: &[i32; 3]) -> bool {
    *spin == [0; 3]
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DirectionV1 {
    Forward,
    Right,
    Back,
    Left,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SunV1 {
    /// Degrees from +x towards +z, 0 to 360.
    azimuth_deg: f32,
    /// Degrees above the horizon, `sun::MIN_ELEVATION` to `sun::MAX_ELEVATION`.
    elevation_deg: f32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObstacleV1 {
    kind: KindV1,
    /// Tells obstacles of one kind apart ("wall 2"), 1 to `MAX_NUMBER`, unique per kind.
    number: u32,
    position: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum KindV1 {
    Wall,
    Pillar,
    Ramp,
    ThinPillar,
    NarrowBarrier,
    LowBlock,
}

/// Only the version, read first so that a newer file gets a clear message.
#[derive(Deserialize)]
struct VersionProbe {
    version: u64,
}

impl From<Direction> for DirectionV1 {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Forward => Self::Forward,
            Direction::Right => Self::Right,
            Direction::Back => Self::Back,
            Direction::Left => Self::Left,
        }
    }
}

impl From<DirectionV1> for Direction {
    fn from(direction: DirectionV1) -> Self {
        match direction {
            DirectionV1::Forward => Self::Forward,
            DirectionV1::Right => Self::Right,
            DirectionV1::Back => Self::Back,
            DirectionV1::Left => Self::Left,
        }
    }
}

impl From<ObstacleKind> for KindV1 {
    fn from(kind: ObstacleKind) -> Self {
        match kind {
            ObstacleKind::Wall => Self::Wall,
            ObstacleKind::Pillar => Self::Pillar,
            ObstacleKind::Ramp => Self::Ramp,
            ObstacleKind::ThinPillar => Self::ThinPillar,
            ObstacleKind::NarrowBarrier => Self::NarrowBarrier,
            ObstacleKind::LowBlock => Self::LowBlock,
        }
    }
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

// ---------------------------------------------------------------------------------------
// Errors.

/// Why a scene file could not be read, checked or written.
#[derive(Debug)]
pub enum SceneError {
    /// A file system step failed; `step` says which.
    Io {
        step: &'static str,
        source: io::Error,
    },
    TooLarge,
    /// Not JSON, or not the structure of the format (with line and column).
    Json(serde_json::Error),
    UnsupportedVersion(u64),
    NotFinite {
        what: String,
    },
    ZeroRotation {
        what: String,
    },
    TooManyObstacles(usize),
    /// A car's `"type"` is not the name of a car type.
    UnknownCarType(String),
    /// Not one to `MAX_CARS` cars.
    CarCount(usize),
    /// `"driven"` names no car of the file.
    UnknownDriven(String),
    /// Two cars of one type have one number.
    DuplicateCar {
        what: String,
    },
    OutOfRange {
        what: String,
        detail: String,
    },
    DuplicateNumber {
        what: String,
    },
    /// The name typed in the panel cannot be a scene file name.
    BadName(&'static str),
    /// There is no `assets` directory, so there is no place for `scenes`.
    NoScenesDir,
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { step, source } => write!(f, "{step}: {source}"),
            Self::TooLarge => write!(f, "the file is larger than {MAX_FILE_BYTES} bytes"),
            Self::Json(error) => write!(f, "{error}"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "unsupported version {version} (this build reads versions 1 and {FORMAT_VERSION})"
            ),
            Self::NotFinite { what } => write!(f, "{what}: a number is not finite"),
            Self::ZeroRotation { what } => {
                write!(f, "{what}: the rotation has zero length")
            }
            Self::TooManyObstacles(count) => {
                write!(f, "{count} obstacles, at most {MAX_OBSTACLES} are allowed")
            }
            Self::UnknownCarType(name) => write!(
                f,
                "car: unknown type \"{name}\" (the known types are {})",
                CarType::names()
            ),
            Self::CarCount(count) => {
                write!(f, "{count} cars, from 1 to {MAX_CARS} are allowed")
            }
            Self::UnknownDriven(name) => {
                write!(f, "driven: there is no car named \"{name}\"")
            }
            Self::DuplicateCar { what } => write!(f, "there are two cars named {what}"),
            Self::OutOfRange { what, detail } => write!(f, "{what}: {detail}"),
            Self::DuplicateNumber { what } => write!(f, "there are two obstacles named {what}"),
            Self::BadName(reason) => write!(f, "{reason}"),
            Self::NoScenesDir => write!(
                f,
                "no `{DIR_NAME}` directory: the `assets` directory was not found"
            ),
        }
    }
}

impl std::error::Error for SceneError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

fn io_error(step: &'static str) -> impl FnOnce(io::Error) -> SceneError {
    move |source| SceneError::Io { step, source }
}

// ---------------------------------------------------------------------------------------
// The checked content of a scene file.

/// One obstacle of a scene file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneObstacle {
    pub kind: ObstacleKind,
    pub number: u32,
    pub pose: Pose,
}

/// One car of a scene file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCar {
    pub car_type: CarType,
    pub number: u32,
    pub pose: Pose,
    pub launch: Launch,
}

/// What a scene file holds, checked: every value is within the editor's limits.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneData {
    /// One to `MAX_CARS` cars.
    pub cars: Vec<SceneCar>,
    /// The index into `cars` of the driven car.
    pub driven: usize,
    pub obstacles: Vec<SceneObstacle>,
    pub sun: Sun,
}

impl SceneData {
    /// The scene as the editor has it: the layout (where `reset` puts everything, not
    /// where a running car is now) and the sun.
    pub fn capture(layout: &Layout, sun: Sun) -> Self {
        Self {
            cars: layout
                .cars
                .iter()
                .map(|c| SceneCar {
                    car_type: c.car_type,
                    number: c.number,
                    pose: c.pose,
                    launch: c.launch,
                })
                .collect(),
            driven: layout.driven_index(),
            obstacles: layout
                .obstacles
                .iter()
                .map(|o| SceneObstacle {
                    kind: o.kind,
                    number: o.number,
                    pose: o.pose,
                })
                .collect(),
            sun,
        }
    }

    /// The type of the driven car.
    pub fn driven_type(&self) -> CarType {
        self.cars
            .get(self.driven)
            .map_or_else(CarType::default, |c| c.car_type)
    }

    /// Puts the layout into `sim` (undamaged cars at rest, new ids); the sun is for the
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
    }

    /// Starts the scene as Enter would: the layout, then every car's launch. Used for
    /// `--scene`, in the window and headless alike.
    pub fn start(&self, sim: &mut CarSim) {
        self.apply(sim);
        sim.launch_all();
    }

    /// The file text: pretty JSON with short number arrays on one line, and a final
    /// newline.
    pub fn to_json(&self) -> Result<String, SceneError> {
        let driven = self.cars.get(self.driven);
        let file = FileV2 {
            version: FORMAT_VERSION,
            cars: self
                .cars
                .iter()
                .map(|c| CarV2 {
                    car_type: c.car_type.name().to_string(),
                    number: c.number,
                    position: c.pose.position.to_array(),
                    rotation: c.pose.rotation.to_array(),
                    launch: LaunchV1 {
                        speed_kmh: c.launch.speed_kmh,
                        direction: c.launch.direction.into(),
                        spin_dps: c.launch.spin_dps,
                    },
                })
                .collect(),
            driven: driven.map_or_else(String::new, |c| car_name(c.car_type, c.number)),
            sun: self
                .sun
                .custom_angles()
                .map(|(azimuth_deg, elevation_deg)| SunV1 {
                    azimuth_deg,
                    elevation_deg,
                }),
            obstacles: self
                .obstacles
                .iter()
                .map(|o| ObstacleV1 {
                    kind: o.kind.into(),
                    number: o.number,
                    position: o.pose.position.to_array(),
                    rotation: o.pose.rotation.to_array(),
                })
                .collect(),
        };
        let text = serde_json::to_string_pretty(&file).map_err(SceneError::Json)?;
        let mut text = compact_number_arrays(&text);
        text.push('\n');
        Ok(text)
    }

    /// Reads and checks file text of version 1 or 2.
    pub fn from_json(text: &str) -> Result<Self, SceneError> {
        // Editors on Windows may start a UTF-8 file with a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let probe: VersionProbe = serde_json::from_str(text).map_err(SceneError::Json)?;
        match probe.version {
            1 => checked_v1(serde_json::from_str(text).map_err(SceneError::Json)?),
            v if v == u64::from(FORMAT_VERSION) => {
                checked_v2(serde_json::from_str(text).map_err(SceneError::Json)?)
            }
            other => Err(SceneError::UnsupportedVersion(other)),
        }
    }
}

/// The name of a car in files and messages.
fn car_name(car_type: CarType, number: u32) -> String {
    format!("{} {number}", car_type.name())
}

/// A version-1 file is one car of its type, driven, with the file's launch.
fn checked_v1(file: FileV1) -> Result<SceneData, SceneError> {
    let car_type = match &file.car.car_type {
        None => CarType::Sedan,
        Some(name) => checked_type(name)?,
    };
    let pose = checked_pose(
        "car",
        file.car.position,
        file.car.rotation,
        car_type.bounds(),
    )?;
    let car = SceneCar {
        car_type,
        number: 1,
        pose,
        launch: checked_launch("launch", &file.launch)?,
    };
    Ok(SceneData {
        cars: vec![car],
        driven: 0,
        obstacles: checked_obstacles(&file.obstacles)?,
        sun: checked_sun(file.sun.as_ref())?,
    })
}

fn checked_v2(file: FileV2) -> Result<SceneData, SceneError> {
    if !(1..=MAX_CARS).contains(&file.cars.len()) {
        return Err(SceneError::CarCount(file.cars.len()));
    }
    let mut cars: Vec<SceneCar> = Vec::with_capacity(file.cars.len());
    for car in &file.cars {
        let car_type = checked_type(&car.car_type)?;
        let what = car_name(car_type, car.number);
        checked_number(&what, car.number)?;
        if cars
            .iter()
            .any(|c| c.car_type == car_type && c.number == car.number)
        {
            return Err(SceneError::DuplicateCar { what });
        }
        let pose = checked_pose(&what, car.position, car.rotation, car_type.bounds())?;
        let launch = checked_launch(&format!("{what} launch"), &car.launch)?;
        cars.push(SceneCar {
            car_type,
            number: car.number,
            pose,
            launch,
        });
    }
    let driven = cars
        .iter()
        .position(|c| car_name(c.car_type, c.number) == file.driven)
        .ok_or_else(|| SceneError::UnknownDriven(quoted(&file.driven)))?;
    Ok(SceneData {
        cars,
        driven,
        obstacles: checked_obstacles(&file.obstacles)?,
        sun: checked_sun(file.sun.as_ref())?,
    })
}

/// The start of a string from a file, short enough for a message.
fn quoted(text: &str) -> String {
    text.chars().take(QUOTED_CHARS).collect()
}

fn checked_type(name: &str) -> Result<CarType, SceneError> {
    CarType::from_name(name).ok_or_else(|| SceneError::UnknownCarType(quoted(name)))
}

fn checked_number(what: &str, number: u32) -> Result<(), SceneError> {
    if (1..=MAX_NUMBER).contains(&number) {
        Ok(())
    } else {
        Err(SceneError::OutOfRange {
            what: what.to_string(),
            detail: format!("the number must be from 1 to {MAX_NUMBER}"),
        })
    }
}

fn checked_obstacles(file: &[ObstacleV1]) -> Result<Vec<SceneObstacle>, SceneError> {
    if file.len() > MAX_OBSTACLES {
        return Err(SceneError::TooManyObstacles(file.len()));
    }
    let mut obstacles: Vec<SceneObstacle> = Vec::with_capacity(file.len());
    for obstacle in file {
        let kind = ObstacleKind::from(obstacle.kind);
        let what = format!("{} {}", kind.name(), obstacle.number);
        checked_number(&what, obstacle.number)?;
        if obstacles
            .iter()
            .any(|o| o.kind == kind && o.number == obstacle.number)
        {
            return Err(SceneError::DuplicateNumber { what });
        }
        let bounds = editor::obstacle_bounds(kind);
        let pose = checked_pose(&what, obstacle.position, obstacle.rotation, bounds)?;
        obstacles.push(SceneObstacle {
            kind,
            number: obstacle.number,
            pose,
        });
    }
    Ok(obstacles)
}

fn checked_launch(what: &str, launch: &LaunchV1) -> Result<Launch, SceneError> {
    if launch.speed_kmh > editor::MAX_SPEED_KMH {
        return Err(SceneError::OutOfRange {
            what: what.to_string(),
            detail: format!(
                "speed {} km/h is above {} km/h",
                launch.speed_kmh,
                editor::MAX_SPEED_KMH
            ),
        });
    }
    if launch
        .spin_dps
        .iter()
        .any(|v| v.unsigned_abs() > editor::MAX_SPIN_DPS.unsigned_abs())
    {
        return Err(SceneError::OutOfRange {
            what: what.to_string(),
            detail: format!(
                "spin must be within {} degrees per second about each axis",
                editor::MAX_SPIN_DPS
            ),
        });
    }
    Ok(Launch {
        speed_kmh: launch.speed_kmh,
        direction: launch.direction.into(),
        spin_dps: launch.spin_dps,
    })
}

fn checked_sun(file: Option<&SunV1>) -> Result<Sun, SceneError> {
    let mut sun = Sun::default();
    if let Some(angles) = file {
        let (azimuth, elevation) = (angles.azimuth_deg, angles.elevation_deg);
        if !azimuth.is_finite() || !elevation.is_finite() {
            return Err(SceneError::NotFinite {
                what: "sun".to_string(),
            });
        }
        if !(0.0..=360.0).contains(&azimuth)
            || !(sun::MIN_ELEVATION..=sun::MAX_ELEVATION).contains(&elevation)
        {
            return Err(SceneError::OutOfRange {
                what: "sun".to_string(),
                detail: format!(
                    "azimuth must be from 0 to 360 degrees and elevation from {} to {}",
                    sun::MIN_ELEVATION,
                    sun::MAX_ELEVATION
                ),
            });
        }
        sun.set_angles(azimuth, elevation);
    }
    Ok(sun)
}

/// Checks a pose against the editor's limits for an object of `bounds`.
fn checked_pose(
    what: &str,
    position: [f32; 3],
    rotation: [f32; 4],
    bounds: [Vec3; 2],
) -> Result<Pose, SceneError> {
    if !position.iter().chain(&rotation).all(|v| v.is_finite()) {
        return Err(SceneError::NotFinite {
            what: what.to_string(),
        });
    }
    // In f64, so that very large or very small finite values cannot overflow.
    let wide = rotation.map(f64::from);
    let length_squared: f64 = wide.iter().map(|v| v * v).sum();
    let length = length_squared.sqrt();
    if length < MIN_ROTATION_LENGTH {
        return Err(SceneError::ZeroRotation {
            what: what.to_string(),
        });
    }
    let rotation = if (length_squared - 1.0).abs() <= UNIT_TOLERANCE {
        Quat::from_array(rotation)
    } else {
        Quat::from_array(wide.map(|v| (v / length) as f32))
    };
    let pose = Pose {
        position: Vec3::from_array(position),
        rotation,
    };
    let limited = editor::clamped(pose, bounds);
    if limited.position.distance(pose.position) > POSITION_TOLERANCE {
        let floor = editor::floor_height(rotation, bounds);
        let [x, y, z] = position;
        return Err(SceneError::OutOfRange {
            what: what.to_string(),
            detail: format!(
                "position ({x}, {y}, {z}) is outside the editor's limits: x and z from \
                 -{area} to {area} m, y from {floor:.3} to {top} m with this rotation",
                area = editor::AREA,
                top = editor::MAX_HEIGHT,
            ),
        });
    }
    Ok(limited)
}

/// Puts each array of plain numbers of pretty-printed JSON on one line:
/// `[\n  1.0,\n  2.0\n]` becomes `[1.0, 2.0]`. Other arrays stay as they are. The format
/// has no strings with brackets in them.
fn compact_number_arrays(pretty: &str) -> String {
    let mut out = String::with_capacity(pretty.len());
    let mut rest = pretty;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let numbers = after
            .find(']')
            .map(|close| &after[..close])
            .filter(|inside| {
                inside
                    .chars()
                    .all(|c| c.is_ascii_digit() || " \t\r\n,.-+eE".contains(c))
            });
        match numbers {
            Some(inside) => {
                out.push('[');
                let values: Vec<&str> = inside
                    .split(',')
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .collect();
                out.push_str(&values.join(", "));
                out.push(']');
                rest = &after[inside.len() + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------------------
// Files.

/// Reads and checks a scene file.
pub fn load_file(path: &Path) -> Result<SceneData, SceneError> {
    let file = File::open(path).map_err(io_error("cannot open the file"))?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(io_error("cannot read the file"))?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(SceneError::TooLarge);
    }
    SceneData::from_json(&text)
}

/// Writes a scene file. The text is checked to load again first; it is written to a
/// temporary file beside `path`, which then replaces `path`. On failure `path` is
/// unchanged and the temporary file is removed.
pub fn save_file(path: &Path, scene: &SceneData) -> Result<(), SceneError> {
    let text = scene.to_json()?;
    SceneData::from_json(&text)?;
    let mut temporary_name = path
        .file_name()
        .ok_or(SceneError::BadName("the path has no file name"))?
        .to_os_string();
    temporary_name.push(".tmp");
    let temporary = path.with_file_name(temporary_name);
    let written = write_synced(&temporary, text.as_bytes())
        .and_then(|()| fs::rename(&temporary, path).map_err(io_error("cannot replace the file")));
    if written.is_err() {
        // Best effort: the temporary file may not even exist.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), SceneError> {
    let step = "cannot write the temporary file";
    let mut file = File::create(path).map_err(io_error(step))?;
    file.write_all(bytes).map_err(io_error(step))?;
    file.sync_all().map_err(io_error(step))
}

/// The `scenes` directory next to `assets`; `None` without an `assets` directory. It may
/// not exist yet.
pub fn scenes_dir() -> Option<PathBuf> {
    let assets = assets::find_assets_dir()?;
    Some(assets.parent()?.join(DIR_NAME))
}

/// The plain scene name of what was typed: surrounding spaces and one `.json` at the end
/// are dropped. Only ASCII letters, digits, `-` and `_` are allowed (so no path
/// separators, dots or drive letters), at most `MAX_NAME_LEN` of them, and not a name that
/// Windows reserves for a device.
pub fn plain_name(typed: &str) -> Result<&str, SceneError> {
    let trimmed = typed.trim();
    let name = trimmed.strip_suffix(".json").unwrap_or(trimmed);
    if name.is_empty() {
        return Err(SceneError::BadName("type a file name first"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(SceneError::BadName("the name is too long"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SceneError::BadName(
            "use only letters, digits, - and _ in the name",
        ));
    }
    let upper = name.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        return Err(SceneError::BadName("Windows reserves this name"));
    }
    Ok(name)
}

/// The names of the scenes in `dir` that can be loaded by name, sorted without regard to
/// case. The files are not read: a broken one is listed and fails when it is loaded. A
/// directory that does not exist holds none.
pub fn list_scenes(dir: &Path) -> Result<Vec<String>, SceneError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("cannot read the scenes directory")(error)),
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json") && path.is_file())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?;
            // Only a name that leads back to this file.
            (plain_name(stem).ok()? == stem).then(|| stem.to_string())
        })
        .collect();
    names.sort_by_cached_key(|name| (name.to_ascii_lowercase(), name.clone()));
    Ok(names)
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
    sun: Sun,
}

impl Baseline {
    fn of(sim: &CarSim, sun: Sun) -> Self {
        Self {
            layout: sim.layout().clone(),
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
            .and_then(|stem| plain_name(stem).ok())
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
            .ok_or(SceneError::NoScenesDir)
            .and_then(list_scenes)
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
        self.baseline.layout != *sim.layout() || self.baseline.sun != sun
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
    fn path_of(&self, typed: &str) -> Result<(String, PathBuf), SceneError> {
        let name = plain_name(typed)?.to_string();
        let dir = self.dir.as_ref().ok_or(SceneError::NoScenesDir)?;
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
        let scene = SceneData::capture(sim.layout(), sun);
        let saved = self
            .dir
            .as_ref()
            .ok_or(SceneError::NoScenesDir)
            .and_then(|dir| {
                fs::create_dir_all(dir).map_err(io_error("cannot create the directory"))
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
                self.report(format!("loaded {shown}{hint}"), false);
            }
            Err(error) => self.report(format!("cannot load {shown}: {error}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::car::{self, CAR_REST_HEIGHT, DEFAULT_CAR};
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
        SceneData::capture(sim.layout(), Sun::default())
    }

    /// A scene with values that are not round decimals.
    fn edited_scene() -> SceneData {
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        editor.select(Some(editor::Object::Car(DEFAULT_CAR)));
        editor.set_position(&mut sim, Vec3::new(12.345_678, 3.3, -7.1));
        editor.set_car_angles(&mut sim, [33.3, -12.7, 101.1]);
        editor.add(
            &mut sim,
            ObstacleKind::Pillar,
            Vec3::new(-40.123, 0.0, 17.77),
        );
        editor.command(&mut sim, editor::Command::YawLeft);
        editor.add(&mut sim, ObstacleKind::Wall, Vec3::new(60.5, 0.0, -0.1));
        editor.add(&mut sim, ObstacleKind::Ramp, Vec3::new(20.0, 0.0, 5.0));
        editor.set_speed_kmh(&mut sim, 77);
        editor.set_direction(&mut sim, Direction::Left);
        editor.set_spin_dps(&mut sim, [-90, 45, 0]);
        let mut sun = Sun::default();
        sun.set_angles(123.456, 17.3);
        SceneData::capture(sim.layout(), sun)
    }

    #[test]
    fn a_ramp_and_a_launch_spin_are_saved_and_checked() {
        let text = edited_scene().to_json().expect("serializes");
        assert!(text.contains("\"kind\": \"ramp\"") && text.contains("\"spin_dps\": [-90, 45, 0]"));
        // A still launch leaves the key out, so older files read as before.
        assert!(
            !default_scene()
                .to_json()
                .expect("serializes")
                .contains("spin")
        );
        let fast = text.replace("[-90, 45, 0]", "[-90, 45, 721]");
        assert!(matches!(
            SceneData::from_json(&fast),
            Err(SceneError::OutOfRange { .. })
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
    fn floats_round_trip_exactly() {
        // xorshift64* over bit patterns; every finite f32 must come back unchanged.
        let mut state: u64 = 12345;
        for _ in 0..200_000 {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let value = f32::from_bits((state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32);
            if !value.is_finite() {
                continue;
            }
            let text = serde_json::to_string(&value).expect("serializes");
            let back: f32 = serde_json::from_str(&text).expect("parses");
            assert_eq!(back.to_bits(), value.to_bits(), "{text}");
        }
    }

    #[test]
    fn the_file_is_readable() {
        let text = default_scene().to_json().expect("serializes");
        assert!(text.starts_with("{\n  \"version\": 2,\n"), "{text}");
        assert!(text.contains("\"driven\": \"sedan 1\""), "{text}");
        assert!(text.contains("\"position\": [50.0, 0.845, 0.0]"), "{text}");
        assert!(
            text.contains("\"rotation\": [0.0, 1.0, 0.0, 0.0]"),
            "{text}"
        );
        assert!(text.contains("\"direction\": \"forward\""), "{text}");
        assert!(text.contains("\"sun\": null"), "{text}");
        assert!(text.contains("\"kind\": \"pillar\""), "{text}");
        assert!(!text.contains("id"), "no ids in the file: {text}");
        assert_eq!(
            compact_number_arrays("{\"a\": [\n  1,\n  -2.5e-3\n], \"b\": [\n  {}\n]}"),
            "{\"a\": [1, -2.5e-3], \"b\": [\n  {}\n]}"
        );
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

    fn error_of(text: &str) -> SceneError {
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
        assert_eq!(SceneData::capture(sim.layout(), back.sun), back);
    }

    #[test]
    fn a_scene_of_two_cars_round_trips_and_loads() {
        let scene = two_car_scene();
        let text = scene.to_json().expect("serializes");
        assert!(text.contains("\"driven\": \"crossover 3\""), "{text}");
        let back = SceneData::from_json(&text).expect("loads");
        assert_bits_equal(&scene, &back);
        assert_eq!(back.to_json().expect("serializes"), text);
        let mut sim = CarSim::new();
        back.apply(&mut sim);
        assert_eq!((sim.car_count(), sim.driven_index()), (2, 1));
        assert_eq!(sim.car_name(1), "crossover 3");
        assert_eq!(SceneData::capture(sim.layout(), back.sun), back);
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
                error @ SceneError::UnknownCarType(_) => error.to_string(),
                other => panic!("{bad:?}: {other}"),
            };
            assert!(
                message.contains(&format!("\"{bad}\"")) && message.contains("sedan, crossover"),
                "{message}"
            );
        }
        assert!(matches!(
            error_of(&version_1("\"type\": 3, ")),
            SceneError::Json(_)
        ));
    }

    #[test]
    fn the_cars_of_a_file_are_checked() {
        let text = two_car_scene().to_json().expect("serializes");
        let with = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        };
        assert!(matches!(
            error_of(&with(
                "\"driven\": \"crossover 3\"",
                "\"driven\": \"sedan 3\""
            )),
            SceneError::UnknownDriven(_)
        ));
        let long = format!("\"driven\": \"{}\"", "x".repeat(10_000));
        assert!(
            error_of(&with("\"driven\": \"crossover 3\"", &long))
                .to_string()
                .len()
                < 100
        );
        assert!(matches!(
            error_of(&with("\"type\": \"crossover\"", "\"type\": \"truck\"")),
            SceneError::UnknownCarType(_)
        ));
        assert!(matches!(
            error_of(&with("\"number\": 3", "\"number\": 0")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&with("\"speed_kmh\": 30", "\"speed_kmh\": 200")),
            SceneError::OutOfRange { .. }
        ));
        let mut scene = two_car_scene();
        scene.cars[1].car_type = scene.cars[0].car_type;
        scene.cars[1].number = scene.cars[0].number;
        let twins = scene.to_json().expect("serializes");
        assert!(matches!(error_of(&twins), SceneError::DuplicateCar { .. }));
        // One to `MAX_CARS` cars.
        let car = scene.cars[0];
        scene.cars = (1..=MAX_CARS as u32 + 1)
            .map(|number| SceneCar { number, ..car })
            .collect();
        scene.driven = 0;
        assert!(matches!(
            error_of(&scene.to_json().expect("serializes")),
            SceneError::CarCount(5)
        ));
        scene.cars.clear();
        assert!(matches!(
            error_of(&scene.to_json().expect("serializes")),
            SceneError::CarCount(0)
        ));
    }

    #[test]
    fn the_pose_is_checked_against_the_bounds_of_the_type() {
        // A car upside down 0.7 m up: its sedan roof is 0.65 m, its crossover roof 0.85 m.
        let upside_down = "[0.0, 0.0, 1.0, 0.0]";
        let text = edited("[0.0, 1.0, 0.0, 0.0]", upside_down)
            .replace("[50.0, 0.845, 0.0]", "[50.0, 0.7, 0.0]");
        assert!(SceneData::from_json(&text).is_ok());
        let crossover = text
            .replace("\"type\": \"sedan\"", "\"type\": \"crossover\"")
            .replace("\"driven\": \"sedan 1\"", "\"driven\": \"crossover 1\"");
        let message = error_of(&crossover).to_string();
        assert!(
            message.starts_with("crossover 1: position (50, 0.7, 0)"),
            "{message}"
        );
        let higher = crossover.replace("[50.0, 0.7, 0.0]", "[50.0, 0.86, 0.0]");
        assert!(SceneData::from_json(&higher).is_ok());
    }

    /// Every scene of the repository is version 2 and is written again as it is.
    #[test]
    fn the_scenes_of_the_repository_are_written_as_they_are() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
        let mut count = 0;
        for entry in fs::read_dir(&dir).expect("scenes directory") {
            let path = entry.expect("entry").path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let text = fs::read_to_string(&path)
                .expect("read")
                .replace("\r\n", "\n");
            let scene = SceneData::from_json(&text).expect("loads");
            assert_eq!(
                scene.to_json().expect("serializes"),
                text,
                "{}",
                path.display()
            );
            count += 1;
        }
        assert!(count >= 9, "{count} scenes");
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
        assert!(matches!(error_of("not json"), SceneError::Json(_)));
        assert!(matches!(error_of("{}"), SceneError::Json(_)));
        assert!(matches!(
            error_of(&edited("\"version\": 2", "\"version\": 3")),
            SceneError::UnsupportedVersion(3)
        ));
        assert!(matches!(
            error_of(&edited("\"version\": 2", "\"version\": 2, \"extra\": 0")),
            SceneError::Json(_)
        ));
        assert!(matches!(
            error_of(&edited("\"speed_kmh\": 0", "\"speed_kmh\": 151")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"speed_kmh\": 0", "\"speed_kmh\": -5")),
            SceneError::Json(_)
        ));
        assert!(matches!(
            error_of(&edited("\"forward\"", "\"sideways\"")),
            SceneError::Json(_)
        ));
        // JSON has no NaN or infinity; numbers too large for f32 are parse errors.
        for big in ["1e39", "1e300", "1e400"] {
            let text = edited("[50.0, 0.845, 0.0]", &format!("[{big}, 0.845, 0.0]"));
            let error = error_of(&text);
            assert!(error.to_string().contains("out of range"), "{error}");
        }
        // Non-finite values that get past the parser anyway are caught.
        let bounds = CarType::Sedan.bounds();
        let nan = checked_pose("car", [f32::NAN, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], bounds);
        assert!(matches!(nan, Err(SceneError::NotFinite { .. })));
        let inf = checked_pose(
            "car",
            [0.0, 1.0, 0.0],
            [f32::INFINITY, 0.0, 0.0, 1.0],
            bounds,
        );
        assert!(matches!(inf, Err(SceneError::NotFinite { .. })));
        // Tiny but not zero is still too short to give a direction.
        let tiny = checked_pose("car", [0.0, 1.0, 0.0], [1e-30, 0.0, 0.0, 0.0], bounds);
        assert!(matches!(tiny, Err(SceneError::ZeroRotation { .. })));
        assert!(matches!(
            error_of(&edited("[0.0, 1.0, 0.0, 0.0]", "[0.0, 0.0, 0.0, 0.0]")),
            SceneError::ZeroRotation { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[150.0, 0.845, 0.0]")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 0.5, 0.0]")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 25.0, 0.0]")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"number\": 1", "\"number\": 0")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited("\"number\": 1", "\"number\": 10000")),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"sun\": null",
                "\"sun\": {\"azimuth_deg\": 10.0, \"elevation_deg\": 2.0}"
            )),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"sun\": null",
                "\"sun\": {\"azimuth_deg\": -0.5, \"elevation_deg\": 20.0}"
            )),
            SceneError::OutOfRange { .. }
        ));
        assert!(matches!(
            error_of(&edited(
                "\"wall\",\n      \"number\": 1",
                "\"wall\",\n      \"number\": 0"
            )),
            SceneError::OutOfRange { .. }
        ));
        // Two walls named "wall 1".
        let text = edited("\"kind\": \"pillar\"", "\"kind\": \"wall\"");
        assert!(matches!(
            error_of(&text),
            SceneError::DuplicateNumber { .. }
        ));
        // Errors say what is wrong and where.
        let message = error_of(&edited("[50.0, 0.845, 0.0]", "[50.0, 0.845, -97.0]")).to_string();
        assert!(
            message.starts_with("sedan 1: position (50, 0.845, -97)"),
            "{message}"
        );
        assert!(message.contains("from -96 to 96 m"), "{message}");
        let message = error_of(&edited("\"version\": 2", "\"version\": 2,,")).to_string();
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
        assert!(matches!(error_of(&text), SceneError::TooManyObstacles(33)));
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
    fn names_are_plain() {
        assert_eq!(plain_name(" crash_1 ").ok(), Some("crash_1"));
        assert_eq!(plain_name("crash-1.json").ok(), Some("crash-1"));
        for bad in [
            "", "  ", "a/b", "a\\b", "..", "../x", "c:x", "a.b", "con", "Nul", "COM1", "lpt9",
            "x y", "élan", ".json",
        ] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
        }
        assert!(plain_name(&"a".repeat(MAX_NAME_LEN)).is_ok());
        assert!(plain_name(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
        assert!(plain_name("console").is_ok());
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
            Err(SceneError::Io { .. })
        ));
        fs::write(dir.join("broken.json"), "{\"version\": 1, ").expect("writes");
        assert!(matches!(
            load_file(&dir.join("broken.json")),
            Err(SceneError::Json(_))
        ));
        fs::write(
            dir.join("huge.json"),
            vec![b' '; MAX_FILE_BYTES as usize + 1],
        )
        .expect("w");
        assert!(matches!(
            load_file(&dir.join("huge.json")),
            Err(SceneError::TooLarge)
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
        let saved = SceneData::capture(sim.layout(), sun);
        // Change everything, then load: the saved scene is back, and one undo brings
        // the changes back.
        editor.add(&mut sim, ObstacleKind::Wall, Vec3::new(30.0, 0.0, 30.0));
        editor.set_speed_kmh(&mut sim, 40);
        sun.set_angles(200.0, 30.0);
        assert!(files.unsaved(&sim, sun));
        let changed = SceneData::capture(sim.layout(), sun);
        files.load("first", &mut sim, &mut editor, &mut sun);
        let message = files.message().map(|m| m.text.clone()).unwrap_or_default();
        assert!(message.contains("Ctrl+Z"), "{message}");
        let now = |sim: &CarSim, sun: Sun| SceneData::capture(sim.layout(), sun);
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
        assert_eq!(list_scenes(&dir.join("missing")).expect("lists"), [""; 0]);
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
            list_scenes(&dir).expect("lists"),
            ["alpha", "Beta", "zebra"]
        );
        // A file where the directory should be is an error, not a panic.
        assert!(list_scenes(&dir.join("notes.txt")).is_err());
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
