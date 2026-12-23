//! The list of cars, read from `assets/car_list.json`, so that a car variant can be added
//! without recompiling. Each car has a name (in level files and on the command line), a
//! label, a model file, a car data file and one of the built-in shape sets
//! (`car_type::Shape`). A program installs the list once, at start and before anything
//! asks for a car (`install_from`); without that, or if the file cannot be used, the list
//! is the built-in one. It is not read again while the program runs; the car data files it
//! names are hot reloaded.

use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::car_type::Shape;
use engine::module::hash::Fnv1a64;

/// Path of the list below the assets directory.
pub const LIST_FILE: &str = "car_list.json";

/// How many cars a list holds at most (each has a watched data file and a model).
pub const MAX_CAR_TYPES: usize = 16;

const VERSION: u64 = 1;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const MAX_NAME: usize = 32;
const MAX_LABEL: usize = 40;
const MAX_FILE_NAME: usize = 64;

/// One car of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct CarEntry {
    pub(crate) name: String,
    pub(crate) label: String,
    /// Below the assets directory.
    pub(crate) model_file: String,
    /// Below the assets directory.
    pub(crate) data_file: String,
    pub(crate) shape: &'static Shape,
}

impl CarEntry {
    fn new(name: &str, label: &str, model: &str, data: &str, shape: &'static Shape) -> Self {
        Self {
            name: name.to_string(),
            label: label.to_string(),
            model_file: format!("models/{model}"),
            data_file: format!("cars/{data}"),
            shape,
        }
    }
}

/// The cars, in the order of the type selector and the Add menu; never empty. The first is
/// the car of the default scene.
#[derive(Clone, Debug, PartialEq)]
pub struct CarList {
    cars: Vec<CarEntry>,
}

#[derive(Deserialize)]
struct VersionProbe {
    version: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(rename = "version")]
    _version: u64,
    cars: Vec<FileCar>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileCar {
    name: String,
    label: String,
    model: String,
    data: String,
    shape: String,
}

/// Why a list file cannot be used.
#[derive(Debug)]
pub enum CarListError {
    Io(std::io::Error),
    TooLarge,
    Json(serde_json::Error),
    Version(u64),
    Invalid(String),
}

impl fmt::Display for CarListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::TooLarge => write!(f, "the file is larger than {MAX_FILE_BYTES} bytes"),
            Self::Json(error) => write!(f, "{error}"),
            Self::Version(version) => {
                write!(f, "version {version} is not supported (expected {VERSION})")
            }
            Self::Invalid(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for CarListError {}

/// `install` came after the list was already in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListInUse;

impl fmt::Display for ListInUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the car list is already in use")
    }
}

impl std::error::Error for ListInUse {}

impl CarList {
    /// The list without a file: the sedan and the crossover.
    pub fn built_in() -> Self {
        Self {
            cars: vec![
                CarEntry::new("sedan", "Sedan", "sedan.glb", "sedan.json", &Shape::SEDAN),
                CarEntry::new(
                    "crossover",
                    "Crossover",
                    "crossover.glb",
                    "crossover.json",
                    &Shape::CROSSOVER,
                ),
            ],
        }
    }

    pub fn cars(&self) -> &[CarEntry] {
        &self.cars
    }

    /// Reads and checks the text of a list file.
    pub fn from_json(text: &str) -> Result<Self, CarListError> {
        // Editors on Windows may start a UTF-8 file with a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let probe: VersionProbe = serde_json::from_str(text).map_err(CarListError::Json)?;
        if probe.version != VERSION {
            return Err(CarListError::Version(probe.version));
        }
        let file: File = serde_json::from_str(text).map_err(CarListError::Json)?;
        if !(1..=MAX_CAR_TYPES).contains(&file.cars.len()) {
            return Err(CarListError::Invalid(format!(
                "there must be 1 to {MAX_CAR_TYPES} cars, not {}",
                file.cars.len()
            )));
        }
        let mut cars: Vec<CarEntry> = Vec::with_capacity(file.cars.len());
        for car in file.cars {
            let entry = checked(&car)?;
            if cars.iter().any(|other| other.name == entry.name) {
                return Err(CarListError::Invalid(format!(
                    "two cars are named \"{}\"",
                    entry.name
                )));
            }
            cars.push(entry);
        }
        Ok(Self { cars })
    }

    /// Reads and checks a list file.
    pub fn load(path: &Path) -> Result<Self, CarListError> {
        let file = std::fs::File::open(path).map_err(CarListError::Io)?;
        let mut text = String::new();
        file.take(MAX_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(CarListError::Io)?;
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(CarListError::TooLarge);
        }
        Self::from_json(&text)
    }

    /// The list in `assets`, or the built-in one and a line that says why.
    pub fn load_or_built_in(assets: Option<&Path>) -> (Self, Option<String>) {
        let loaded = match assets {
            Some(dir) => {
                let path = dir.join(LIST_FILE);
                Self::load(&path)
                    .map_err(|e| format!("cannot load car list {}: {e}", path.display()))
            }
            None => Err(format!(
                "cannot load car list {LIST_FILE}: cannot find the `assets` directory"
            )),
        };
        match loaded {
            Ok(list) => (list, None),
            Err(error) => {
                let line = format!("{error}; using the built-in list");
                let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
                (Self::built_in(), Some(line))
            }
        }
    }

    /// A fingerprint of what of the list the simulation depends on, the same on every run
    /// and platform: for each car in order its name, model file, data file and shape set.
    /// Labels are left out. It covers the list only, not the contents of the files it
    /// names, nor the tables of the shape sets in the program.
    pub fn fingerprint(&self) -> u64 {
        let mut hash = Fnv1a64::new();
        hash.write(&VERSION.to_le_bytes());
        hash.write(&(self.cars.len() as u64).to_le_bytes());
        for car in &self.cars {
            for text in [&car.name, &car.model_file, &car.data_file] {
                hash.write(&(text.len() as u64).to_le_bytes());
                hash.write(text.as_bytes());
            }
            hash.write(&(car.shape.name().len() as u64).to_le_bytes());
            hash.write(car.shape.name().as_bytes());
        }
        hash.finish()
    }
}

fn checked(car: &FileCar) -> Result<CarEntry, CarListError> {
    let invalid = |what: String| Err(CarListError::Invalid(what));
    let name = car.name.as_str();
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(allowed) {
        return invalid(format!(
            "the name \"{}\" must be 1 to {MAX_NAME} of a-z, 0-9, '-' and '_'",
            name.escape_debug()
        ));
    }
    let label = car.label.as_str();
    if label.trim().is_empty()
        || label.chars().count() > MAX_LABEL
        || label.chars().any(char::is_control)
    {
        return invalid(format!(
            "{name}: the label must be 1 to {MAX_LABEL} characters"
        ));
    }
    for (what, file) in [("model", &car.model), ("data", &car.data)] {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if file.is_empty()
            || file.len() > MAX_FILE_NAME
            || file.starts_with('.')
            || !file.chars().all(allowed)
        {
            return invalid(format!(
                "{name}: \"{}\" is not a plain file name for \"{what}\"",
                file.escape_debug()
            ));
        }
    }
    let Some(shape) = Shape::from_name(&car.shape) else {
        return invalid(format!(
            "{name}: unknown shape \"{}\" (the known shapes are {})",
            car.shape.escape_debug(),
            Shape::names()
        ));
    };
    Ok(CarEntry::new(name, label, &car.model, &car.data, shape))
}

static LIST: OnceLock<CarList> = OnceLock::new();

/// The list in use: the installed one, else the built-in one, which is then fixed too.
pub fn list() -> &'static CarList {
    LIST.get_or_init(CarList::built_in)
}

/// Makes `list` the one in use, for the rest of the run.
pub fn install(list: CarList) -> Result<(), ListInUse> {
    LIST.set(list).map_err(|_| ListInUse)
}

/// Installs the list in `assets`; one with the same cars may be in use already. Returns the line to report if the built-in list is used
/// instead, or if the list came too late.
pub fn install_from(assets: Option<&Path>) -> Option<String> {
    let (list, error) = CarList::load_or_built_in(assets);
    let wanted = list.fingerprint();
    match install(list) {
        Ok(()) => error,
        // The same cars once more, as a second game in one process asks for them.
        Err(_) if self::list().fingerprint() == wanted => error,
        Err(late) => Some(format!("cannot install the car list: {late}")),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn car(name: &str, label: &str, model: &str, data: &str, shape: &str) -> String {
        format!(
            r#"{{"name":"{name}","label":"{label}","model":"{model}","data":"{data}","shape":"{shape}"}}"#
        )
    }

    fn file(cars: &[String]) -> String {
        format!(r#"{{"version":1,"cars":[{}]}}"#, cars.join(","))
    }

    fn good() -> String {
        car("sedan", "Sedan", "sedan.glb", "sedan.json", "sedan")
    }

    #[test]
    fn the_shipped_file_is_the_built_in_list() {
        let (list, error) = CarList::load_or_built_in(Some(&assets()));
        assert_eq!(error, None);
        assert_eq!(list, CarList::built_in());
    }

    #[test]
    fn a_list_is_read_in_its_order() {
        let wagon = car("wagon", "Wagon", "wagon.glb", "wagon.json", "crossover");
        let list = CarList::from_json(&file(&[wagon, good()])).expect("good");
        let names: Vec<&str> = list.cars().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["wagon", "sedan"]);
        assert_eq!(list.cars()[0].model_file, "models/wagon.glb");
        assert_eq!(list.cars()[0].data_file, "cars/wagon.json");
        assert_eq!(list.cars()[0].shape.name(), "crossover");
        // With a byte order mark.
        assert!(CarList::from_json(&format!("\u{feff}{}", file(&[good()]))).is_ok());
    }

    #[test]
    fn a_missing_broken_or_out_of_range_file_keeps_the_built_in_list() {
        let dir = std::env::temp_dir().join(format!("arngine-car-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let many: Vec<String> = (0..=MAX_CAR_TYPES)
            .map(|i| car(&format!("c{i}"), "C", "a.glb", "a.json", "sedan"))
            .collect();
        let with = |name: &str, label: &str, model: &str, data: &str, shape: &str| {
            Some(file(&[car(name, label, model, data, shape)]))
        };
        let cases: Vec<(&str, Option<String>)> = vec![
            ("missing", None),
            ("not JSON", Some("{".to_string())),
            ("no version", Some(r#"{"cars":[]}"#.to_string())),
            ("version 2", Some(r#"{"version":2,"cars":[]}"#.to_string())),
            ("no cars", Some(file(&[]))),
            ("too many", Some(file(&many))),
            ("twice", Some(file(&[good(), good()]))),
            (
                "unknown field",
                Some(r#"{"version":1,"cars":[],"x":1}"#.to_string()),
            ),
            ("empty name", with("", "A", "a.glb", "a.json", "sedan")),
            ("upper case", with("Sedan", "A", "a.glb", "a.json", "sedan")),
            ("space", with("a b", "A", "a.glb", "a.json", "sedan")),
            ("empty label", with("a", " ", "a.glb", "a.json", "sedan")),
            ("shape", with("a", "A", "a.glb", "a.json", "truck")),
            ("parent", with("a", "A", "../a.glb", "a.json", "sedan")),
            ("folder", with("a", "A", "a.glb", "x/a.json", "sedan")),
            ("drive", with("a", "A", "C:a.glb", "a.json", "sedan")),
            ("dots", with("a", "A", "a.glb", "..", "sedan")),
            ("no file", with("a", "A", "", "a.json", "sedan")),
            ("too large", Some(" ".repeat(MAX_FILE_BYTES as usize + 1))),
        ];
        let path = dir.join(LIST_FILE);
        for (case, text) in cases {
            let _ = std::fs::remove_file(&path);
            if let Some(text) = text {
                std::fs::write(&path, text).expect("write");
            }
            let (list, error) = CarList::load_or_built_in(Some(&dir));
            assert_eq!(list, CarList::built_in(), "{case}");
            let error = error.expect(case);
            assert!(
                error.contains(LIST_FILE) && !error.contains('\n'),
                "{case}: {error}"
            );
        }
        let (list, error) = CarList::load_or_built_in(None);
        assert_eq!(list, CarList::built_in());
        assert!(error.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fingerprint_follows_the_simulation_values() {
        let of = |cars: &[String]| CarList::from_json(&file(cars)).expect("good").fingerprint();
        let other = car("b", "B", "b.glb", "b.json", "crossover");
        let base = of(&[good(), other.clone()]);
        let changed = [
            car("sedan2", "Sedan", "sedan.glb", "sedan.json", "sedan"),
            car("sedan", "Sedan", "sedan2.glb", "sedan.json", "sedan"),
            car("sedan", "Sedan", "sedan.glb", "sedan2.json", "sedan"),
            car("sedan", "Sedan", "sedan.glb", "sedan.json", "crossover"),
        ];
        for first in changed {
            assert_ne!(of(&[first.clone(), other.clone()]), base, "{first}");
        }
        assert_ne!(of(&[other.clone(), good()]), base);
        assert_ne!(of(&[good()]), base);
        let label = car("sedan", "Saloon", "sedan.glb", "sedan.json", "sedan");
        assert_eq!(of(&[label, other]), base);
        // Recorded: it must be the same on every run and platform.
        assert_eq!(CarList::built_in().fingerprint(), 0xa10a_f390_559f_e98c);
    }
}
