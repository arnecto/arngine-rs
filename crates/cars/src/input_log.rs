//! A run of the car scene as a file: the scene, who drove which car, what each player held
//! in every tick, and hashes of the state on the way. The same program with the same files
//! runs it again to the same bits, so a run that went differently on two computers of a LAN
//! game can be looked at on both (`docs/PLAN_NETWORK.md`, section 5).

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::car::state::{CarHashes, Component, StateHashes};
use crate::car::{CarsView, MAX_CARS};
use crate::car_list;
use crate::car_type::CarType;
use crate::players::PlayerInput;
use crate::scene_file::SceneData;
use engine::module::hash::Fnv1a64;
use engine::module::level::LevelError;
use engine::module::scene::Scene;

/// Ticks between two hashes of the state: twice a second.
pub const HASH_EVERY: u32 = 30;

const VERSION: u32 = 1;

/// The state after `ticks` ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub ticks: u32,
    pub hashes: StateHashes,
}

/// See the module's description.
#[derive(Clone, Debug, PartialEq)]
pub struct InputLog {
    /// As it was started (`SceneData::start`).
    pub scene: SceneData,
    /// `content_hash` of the computer that made the log.
    pub content: u64,
    /// By player, the index of the car.
    cars: Vec<usize>,
    /// The bytes of the players' inputs (`PlayerInput::to_byte`), tick by tick.
    inputs: Vec<u8>,
    samples: Vec<Sample>,
}

/// Why a log cannot be read or written.
#[derive(Debug)]
pub enum LogError {
    Io(io::Error),
    Json(serde_json::Error),
    Version(u32),
    Scene(LevelError),
    /// Something in it cannot be.
    Invalid(String),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Json(error) => write!(f, "not an input log: {error}"),
            Self::Version(version) => write!(
                f,
                "it has version {version}, this program reads version {VERSION}"
            ),
            Self::Scene(error) => write!(f, "its scene: {error}"),
            Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for LogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Scene(error) => Some(error),
            Self::Version(_) | Self::Invalid(_) => None,
        }
    }
}

/// Numbers of 64 bits are written in hexadecimal: many readers of JSON would round them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    content: String,
    players: Vec<FilePlayer>,
    samples: Vec<FileSample>,
    /// The level file of the scene.
    scene: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FilePlayer {
    /// Its index in the scene.
    car: usize,
    /// Two hexadecimal digits per tick.
    inputs: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSample {
    ticks: u32,
    /// Per car, the hashes in the order of `Component::ALL`.
    cars: Vec<[String; Component::ALL.len()]>,
}

fn hex(value: u64) -> String {
    format!("{value:016x}")
}

fn from_hex(text: &str) -> Result<u64, LogError> {
    let digits = text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit());
    digits
        .then(|| u64::from_str_radix(text, 16).ok())
        .flatten()
        .ok_or_else(|| invalid(format_args!("\"{}\" is no hash", text.escape_debug())))
}

fn invalid(what: fmt::Arguments<'_>) -> LogError {
    LogError::Invalid(what.to_string())
}

impl InputLog {
    /// An empty log of `scene`, whose players drive `cars` (`Players::cars`).
    pub fn new(scene: SceneData, content: u64, cars: &[usize]) -> Self {
        Self {
            scene,
            content,
            cars: cars.to_vec(),
            inputs: Vec::new(),
            samples: Vec::new(),
        }
    }

    /// By player, the index of the car.
    pub fn cars(&self) -> &[usize] {
        &self.cars
    }

    /// How many ticks it holds.
    pub fn ticks(&self) -> usize {
        self.inputs.len() / self.cars.len().max(1)
    }

    /// Adds a tick, with the input of each player.
    pub fn push(&mut self, inputs: &[PlayerInput]) {
        debug_assert_eq!(inputs.len(), self.cars.len());
        self.inputs
            .extend(inputs.iter().map(|input| input.to_byte()));
    }

    /// What `player` held in `tick`.
    pub fn input(&self, player: usize, tick: usize) -> Option<PlayerInput> {
        if player >= self.cars.len() {
            return None;
        }
        let byte = *self.inputs.get(tick * self.cars.len() + player)?;
        PlayerInput::from_byte(byte)
    }

    /// Adds the state after the ticks so far.
    pub fn add_sample(&mut self, sample: Sample) {
        self.samples.push(sample);
    }

    /// In the order of their ticks.
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// The sample after `ticks` ticks, if there is one.
    pub fn sample(&self, ticks: u32) -> Option<&Sample> {
        self.samples.iter().find(|sample| sample.ticks == ticks)
    }

    pub fn to_json(&self) -> Result<String, LogError> {
        let scene = self.scene.to_json().map_err(LogError::Scene)?;
        let players = self.cars.iter().enumerate().map(|(player, &car)| {
            let bytes = self.inputs.iter().skip(player).step_by(self.cars.len());
            FilePlayer {
                car,
                inputs: bytes.map(|byte| format!("{byte:02x}")).collect(),
            }
        });
        let samples = self.samples.iter().map(|sample| FileSample {
            ticks: sample.ticks,
            cars: sample.hashes.cars.iter().map(|car| car.map(hex)).collect(),
        });
        let file = File {
            version: VERSION,
            content: hex(self.content),
            players: players.collect(),
            samples: samples.collect(),
            scene: serde_json::from_str(&scene).map_err(LogError::Json)?,
        };
        serde_json::to_string_pretty(&file).map_err(LogError::Json)
    }

    pub fn from_json(text: &str) -> Result<Self, LogError> {
        #[derive(Deserialize)]
        struct Probe {
            version: u32,
        }
        let probe: Probe = serde_json::from_str(text).map_err(LogError::Json)?;
        if probe.version != VERSION {
            return Err(LogError::Version(probe.version));
        }
        let file: File = serde_json::from_str(text).map_err(LogError::Json)?;
        let scene = SceneData::from_json(&file.scene.to_string()).map_err(LogError::Scene)?;
        let players = file.players.len();
        if players == 0 || players > MAX_CARS {
            return Err(invalid(format_args!("it has {players} players")));
        }
        let mut by_player = Vec::with_capacity(players);
        for (number, player) in (1..).zip(&file.players) {
            by_player.push(input_bytes(&player.inputs, number)?);
        }
        let ticks = by_player[0].len();
        if by_player.iter().any(|bytes| bytes.len() != ticks) {
            return Err(invalid(format_args!(
                "its players do not have the same number of ticks"
            )));
        }
        let inputs = (0..ticks)
            .flat_map(|tick| by_player.iter().map(move |bytes| bytes[tick]))
            .collect();
        let mut samples: Vec<Sample> = Vec::with_capacity(file.samples.len());
        for sample in &file.samples {
            let after_last = samples.last().is_none_or(|last| sample.ticks > last.ticks);
            if !after_last || sample.ticks as usize > ticks {
                return Err(invalid(format_args!(
                    "its hashes after {} ticks are out of place",
                    sample.ticks
                )));
            }
            let mut cars = Vec::with_capacity(sample.cars.len());
            for car in &sample.cars {
                let mut hashes = CarHashes::default();
                for (hash, text) in hashes.iter_mut().zip(car) {
                    *hash = from_hex(text)?;
                }
                cars.push(hashes);
            }
            samples.push(Sample {
                ticks: sample.ticks,
                hashes: StateHashes { cars },
            });
        }
        Ok(Self {
            scene,
            content: from_hex(&file.content)?,
            cars: file.players.iter().map(|player| player.car).collect(),
            inputs,
            samples,
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), LogError> {
        fs::write(path, self.to_json()?).map_err(LogError::Io)
    }

    pub fn load(path: &Path) -> Result<Self, LogError> {
        Self::from_json(&fs::read_to_string(path).map_err(LogError::Io)?)
    }
}

/// The input bytes in `text` of the player with this `number`; each must be an input.
fn input_bytes(text: &str, number: usize) -> Result<Vec<u8>, LogError> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let bytes = pairs.iter().map(|&[high, low]| {
        let byte = (digit(high)? * 16 + digit(low)?) as u8;
        PlayerInput::from_byte(byte).map(PlayerInput::to_byte)
    });
    let bytes: Option<Vec<u8>> = bytes.collect();
    bytes.filter(|_| rest.is_empty()).ok_or_else(|| {
        invalid(format_args!(
            "the inputs of player {number} are not two hexadecimal digits per tick"
        ))
    })
}

/// A hash of all that the run of `scene` depends on besides the inputs and the program: the
/// scene, the car list, and the model and car data files of its cars in `assets`. The line
/// ends of text files do not count, as git changes them on Windows; a file that is missing
/// does.
pub fn content_hash(assets: Option<&Path>, scene: &SceneData) -> Result<u64, LevelError> {
    let mut hasher = Fnv1a64::new();
    hasher.write(scene.to_json()?.as_bytes());
    hasher.write(&car_list::list().fingerprint().to_le_bytes());
    for car_type in CarType::all() {
        if !scene.cars.iter().any(|car| car.car_type == car_type) {
            continue;
        }
        write_file(&mut hasher, assets, car_type.model_file(), false);
        write_file(&mut hasher, assets, car_type.data_file(), true);
    }
    Ok(hasher.finish())
}

/// Writes whether there is a `file` in `assets`, and what is in it, to `hasher`.
fn write_file(hasher: &mut Fnv1a64, assets: Option<&Path>, file: impl AsRef<Path>, is_text: bool) {
    let bytes = assets.and_then(|dir| fs::read(dir.join(file)).ok());
    hasher.write(&[u8::from(bytes.is_some())]);
    let mut bytes = bytes.unwrap_or_default();
    if is_text {
        bytes.retain(|&byte| byte != b'\r');
    }
    hasher.write(&(bytes.len() as u64).to_le_bytes());
    hasher.write(&bytes);
}

/// `content`, the `content_hash` of a scene, for a run in the engine's scene, which has the
/// models of the level as well: with the files of the models from `assets`, if there are any.
/// What a model file refers to in other files is not read.
pub fn content_with_models(content: u64, scene: &Scene, assets: Option<&Path>) -> u64 {
    let objects = scene.capture();
    let models = objects.iter().filter_map(|object| object.values.model());
    let mut paths: Vec<&str> = models.map(|model| &*model.path).collect();
    if paths.is_empty() {
        return content;
    }
    paths.sort_unstable();
    paths.dedup();
    let mut hasher = Fnv1a64::new();
    hasher.write(&content.to_le_bytes());
    for path in paths {
        write_file(&mut hasher, assets, path, false);
    }
    hasher.finish()
}

/// The state of `cars` after `ticks` ticks.
pub fn sample<'a>(cars: impl Into<CarsView<'a>>, ticks: u32) -> Sample {
    Sample {
        ticks,
        hashes: cars.into().component_hashes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::CarSim;
    use crate::players::{Players, scripted_player_input};
    use engine::module::sun::Sun;

    const PLAYERS: usize = 2;

    fn scene() -> SceneData {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes/test-two-head-on.json");
        crate::scene_file::load_file(&path).expect("a shipped scene")
    }

    /// `scene` started with generated bodies.
    fn started(scene: &SceneData) -> CarSim {
        let mut sim = CarSim::new();
        scene.start(&mut sim);
        sim
    }

    fn recorded(ticks: u32) -> (InputLog, u64) {
        let scene = scene();
        let mut sim = started(&scene);
        let players = Players::of(&sim, PLAYERS).expect("two cars");
        let mut log = InputLog::new(scene, 0xfedc_ba98_7654_3210, players.cars());
        for tick in 0..ticks {
            let mut inputs = [0, 1].map(|player| scripted_player_input(player, tick.into()));
            inputs[0].restart = tick == 100;
            players.step(&mut sim, &inputs);
            log.push(&inputs);
            if (tick + 1) % HASH_EVERY == 0 {
                log.add_sample(sample(&sim, tick + 1));
            }
        }
        (log, sim.state_hash())
    }

    #[test]
    fn a_log_read_back_runs_to_the_same_states() {
        let (log, hash) = recorded(240);
        let back = InputLog::from_json(&log.to_json().expect("writes")).expect("reads");
        assert_eq!(back, log);
        assert_eq!((back.ticks(), back.samples().len()), (240, 8));
        assert!(back.input(0, 100).is_some_and(|input| input.restart));
        assert_eq!((back.input(2, 0), back.input(0, 240)), (None, None));

        let mut sim = started(&back.scene);
        let players = Players::with_cars(&sim, back.cars().to_vec()).expect("its cars");
        for tick in 0..back.ticks() {
            let inputs = [0, 1].map(|player| back.input(player, tick).expect("in the log"));
            players.step(&mut sim, &inputs);
            let ticks = tick as u32 + 1;
            if let Some(expected) = back.sample(ticks) {
                assert_eq!(sample(&sim, ticks), *expected);
            }
        }
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn a_broken_log_is_an_error() {
        let (log, _) = recorded(30);
        let text = log.to_json().expect("writes");
        let error = |from: &str, to: &str| {
            let changed = text.replacen(from, to, 1);
            assert_ne!(changed, text, "{from}");
            let error = InputLog::from_json(&changed).expect_err(from);
            error.to_string()
        };
        assert!(error("\"version\": 1", "\"version\": 2").contains("version 2"));
        assert!(error("fedcba98", "fedcba9x").contains("no hash"));
        assert!(error("\"ticks\": 30", "\"ticks\": 31").contains("out of place"));
        assert!(error("\"inputs\": \"00", "\"inputs\": \"").contains("same number"));
        for wrong in ["\"inputs\": \"0", "\"inputs\": \"40", "\"inputs\": \"é0"] {
            assert!(error("\"inputs\": \"00", wrong).contains("player 1"));
        }
        assert!(error("\"sedan\"", "\"truck\"").contains("scene"));
        for length in (0..text.len()).step_by(97) {
            assert!(InputLog::from_json(&text[..length]).is_err());
        }
        assert!(InputLog::load(Path::new("no-such-log.json")).is_err());
    }

    #[test]
    fn the_content_is_that_of_the_scene_and_its_files() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let of = |assets: Option<&Path>, scene: &SceneData| {
            content_hash(assets, scene).expect("a good scene")
        };
        let two = scene();
        let hash = of(Some(&assets), &two);
        assert_eq!(hash, of(Some(&assets), &two));
        assert_ne!(hash, of(None, &two));
        let mut other = two.clone();
        other.cars[0].pose.position.x += 0.25;
        assert_ne!(hash, of(Some(&assets), &other));

        // The files of its cars count, but not their line ends.
        let dir = std::env::temp_dir().join(format!("arngine-content-{}", std::process::id()));
        fs::create_dir_all(dir.join("cars")).expect("a folder");
        let one = SceneData::capture(&CarSim::new(), Sun::default());
        let file = dir.join(CarType::default().data_file());
        let write = |text: &str| fs::write(&file, text).expect("written");
        write("{\n}\n");
        let hash = of(Some(&dir), &one);
        write("{\r\n}\r\n");
        assert_eq!(of(Some(&dir), &one), hash);
        write("{ }\n");
        assert_ne!(of(Some(&dir), &one), hash);
        fs::remove_dir_all(&dir).expect("removed");
    }
}
