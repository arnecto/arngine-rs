//! A project: a folder with `project.json`, `levels/`, `assets/` and, if it is a game,
//! `scripts/`.
//!
//! `project.json` is `{"version": 1, "name": "...", "start_level": "...", "actions": {...}}`,
//! the last two optional. The actions of the game have their keys: `{"jump": ["Space"]}`.
//! Fields that this program does not know are kept when it writes the file.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use engine::module::assets::Folders;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FILE_NAME: &str = "project.json";
const TEMPORARY: &str = "project.json.tmp";
const VERSION: u64 = 1;
const MAX_BYTES: u64 = 64 * 1024;
const LEVELS: &str = "levels";
const ASSETS: &str = "assets";
pub(crate) const SCRIPTS: &str = "scripts";
const ASSET_FOLDERS: [&str; 3] = ["models", "sounds", "effects"];

#[derive(Debug)]
pub(crate) enum ProjectError {
    /// What could not be done to which path, and why.
    Io(&'static str, PathBuf, io::Error),
    NoProject(PathBuf),
    TooLarge(PathBuf),
    Json(PathBuf, serde_json::Error),
    Version(PathBuf),
    StartLevel(PathBuf, String),
    /// The keys of this action are not a list of texts.
    Action(PathBuf, String),
    /// Something that a new project would replace is already there.
    Occupied(PathBuf),
    NoName(PathBuf),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what, path, error) => write!(f, "cannot {what} {}: {error}", path.display()),
            Self::NoProject(dir) => {
                write!(f, "{} is not a project: no {FILE_NAME}", dir.display())
            }
            Self::TooLarge(path) => write!(f, "{} is too large", path.display()),
            Self::Json(path, error) => write!(f, "cannot read {}: {error}", path.display()),
            Self::Version(path) => {
                write!(
                    f,
                    "{}: only \"version\": {VERSION} is known",
                    path.display()
                )
            }
            Self::StartLevel(path, name) => {
                write!(f, "{}: `{name}` is not a level name", path.display())
            }
            Self::Action(path, name) => write!(
                f,
                "{}: the keys of the action `{name}` must be a list like [\"Space\"]",
                path.display()
            ),
            Self::Occupied(path) => write!(
                f,
                "cannot make a project here: {} is already there",
                path.display()
            ),
            Self::NoName(dir) => write!(f, "{} has no folder name", dir.display()),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u64,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_level: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    actions: BTreeMap<String, Value>,
    #[serde(flatten)]
    unknown: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Project {
    pub(crate) dir: PathBuf,
    pub(crate) name: String,
    pub(crate) start_level: Option<String>,
    /// The actions of the game and their keys.
    pub(crate) actions: Vec<(String, Vec<String>)>,
}

impl Project {
    /// Makes a project of the folder `dir`, named after it. Nothing is written if something
    /// there would be replaced.
    pub(crate) fn create(dir: &Path) -> Result<Self, ProjectError> {
        let name = dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ProjectError::NoName(dir.to_path_buf()))?;
        for taken in [FILE_NAME, TEMPORARY, LEVELS, ASSETS] {
            let path = dir.join(taken);
            match path.try_exists() {
                Ok(false) => {}
                Ok(true) => return Err(ProjectError::Occupied(path)),
                Err(error) => return Err(ProjectError::Io("look at", path, error)),
            }
        }
        let folders = ASSET_FOLDERS.map(|folder| dir.join(ASSETS).join(folder));
        for folder in folders.iter().chain([&dir.join(LEVELS)]) {
            fs::create_dir_all(folder)
                .map_err(|error| ProjectError::Io("make", folder.clone(), error))?;
        }
        write(
            dir,
            &Manifest {
                version: VERSION,
                name: name.to_string(),
                start_level: None,
                actions: BTreeMap::new(),
                unknown: BTreeMap::new(),
            },
        )?;
        Ok(Self {
            dir: dir.to_path_buf(),
            name: name.to_string(),
            start_level: None,
            actions: Vec::new(),
        })
    }

    /// Reads the project in `dir`. Writes nothing.
    pub(crate) fn open(dir: &Path) -> Result<Self, ProjectError> {
        let manifest = read(dir)?;
        let actions =
            manifest
                .actions
                .into_iter()
                .map(|(name, keys)| match serde_json::from_value(keys) {
                    Ok(keys) => Ok((name, keys)),
                    Err(_) => Err(ProjectError::Action(dir.join(FILE_NAME), name)),
                });
        Ok(Self {
            actions: actions.collect::<Result<_, _>>()?,
            dir: dir.to_path_buf(),
            name: manifest.name,
            start_level: manifest.start_level,
        })
    }

    /// The folders of the program `program` with this project open: its levels and what
    /// they are made of are the project's.
    pub(crate) fn folders(&self, program: Folders) -> Folders {
        Folders {
            scenes: Some(self.levels()),
            content: Some(self.assets()),
            ..program
        }
    }

    pub(crate) fn levels(&self) -> PathBuf {
        self.dir.join(LEVELS)
    }

    pub(crate) fn assets(&self) -> PathBuf {
        self.dir.join(ASSETS)
    }

    pub(crate) fn scripts(&self) -> PathBuf {
        self.dir.join(SCRIPTS)
    }

    /// The file of the level the project starts with, if it names one.
    pub(crate) fn start_file(&self) -> Option<PathBuf> {
        let name = self.start_level.as_ref()?;
        Some(self.levels().join(format!("{name}.json")))
    }
}

/// Makes `level` the start level of the project in `dir`, if it has none. The file is read
/// again, so that what was changed in it meanwhile stays.
pub(crate) fn set_start_level_if_none(dir: &Path, level: &str) -> Result<(), ProjectError> {
    let mut manifest = read(dir)?;
    if manifest.start_level.is_some() {
        return Ok(());
    }
    manifest.start_level = Some(level.to_string());
    write(dir, &manifest)
}

/// A name of a file in `levels`, not a path that leads elsewhere.
fn is_level_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    !name.contains(['/', '\\', ':'])
        && matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
}

fn read(dir: &Path) -> Result<Manifest, ProjectError> {
    let path = dir.join(FILE_NAME);
    let file = File::open(&path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => ProjectError::NoProject(dir.to_path_buf()),
        _ => ProjectError::Io("open", path.clone(), error),
    })?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| ProjectError::Io("read", path.clone(), error))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(ProjectError::TooLarge(path));
    }
    // Editors on Windows may put a byte order mark first.
    let text = text.trim_start_matches('\u{feff}');
    let value: Value =
        serde_json::from_str(text).map_err(|error| ProjectError::Json(path.clone(), error))?;
    // Before the rest, which another version may have changed.
    if value.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err(ProjectError::Version(path));
    }
    let manifest: Manifest =
        serde_json::from_value(value).map_err(|error| ProjectError::Json(path.clone(), error))?;
    if let Some(name) = &manifest.start_level
        && !is_level_name(name)
    {
        return Err(ProjectError::StartLevel(path, name.clone()));
    }
    Ok(manifest)
}

/// Writes a temporary file and renames it over `project.json`, so that a failed write
/// leaves the old file.
fn write(dir: &Path, manifest: &Manifest) -> Result<(), ProjectError> {
    let path = dir.join(FILE_NAME);
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|error| ProjectError::Json(path.clone(), error))?;
    let temporary = dir.join(TEMPORARY);
    let written = File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, &path));
    if written.is_err() {
        // Best effort: the temporary file may not even exist.
        let _ = fs::remove_file(&temporary);
    }
    written.map_err(|error| ProjectError::Io("write", path, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder `MyGame` for one test.
    fn temp_dir(test: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("arngine-project-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("MyGame");
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn put(dir: &Path, text: &str) {
        fs::write(dir.join(FILE_NAME), text).expect("writes");
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).expect("reads").count()
    }

    #[test]
    fn a_new_project_opens_again() {
        let dir = temp_dir("create");
        fs::write(dir.join("notes.txt"), "kept").expect("writes");
        let made = Project::create(&dir).expect("made");
        assert_eq!((made.name.as_str(), made.start_file()), ("MyGame", None));
        assert_eq!(Project::open(&dir).expect("opens"), made);
        for folder in ["levels", "assets/models", "assets/sounds", "assets/effects"] {
            assert!(dir.join(folder).is_dir(), "{folder}");
        }
        assert_eq!(
            fs::read_to_string(dir.join("notes.txt")).expect("there"),
            "kept"
        );
    }

    #[test]
    fn nothing_is_made_over_what_is_there() {
        for taken in [FILE_NAME, TEMPORARY, LEVELS, ASSETS] {
            let dir = temp_dir(&format!("occupied-{taken}"));
            fs::write(dir.join(taken), "mine").expect("writes");
            let error = Project::create(&dir).expect_err("refused");
            assert!(matches!(error, ProjectError::Occupied(_)), "{error}");
            assert_eq!(entries(&dir), 1);
            assert_eq!(fs::read_to_string(dir.join(taken)).expect("there"), "mine");
        }
    }

    #[test]
    fn what_is_no_project_is_refused_and_left_alone() {
        let dir = temp_dir("refused");
        assert!(matches!(
            Project::open(&dir),
            Err(ProjectError::NoProject(_))
        ));
        assert_eq!(entries(&dir), 0);
        for text in [
            "{",
            "[]",
            r#"{"name": "a"}"#,
            r#"{"version": 2, "name": "a"}"#,
            r#"{"version": 1}"#,
            r#"{"version": 1, "name": 5}"#,
            r#"{"version": 1, "name": "a", "start_level": "../b"}"#,
            r#"{"version": 1, "name": "a", "start_level": ""}"#,
        ] {
            put(&dir, text);
            assert!(Project::open(&dir).is_err(), "{text}");
            assert!(set_start_level_if_none(&dir, "main").is_err(), "{text}");
            assert_eq!(
                fs::read_to_string(dir.join(FILE_NAME)).expect("there"),
                text
            );
            assert_eq!(entries(&dir), 1);
        }
        put(&dir, &" ".repeat(MAX_BYTES as usize + 1));
        assert!(matches!(
            Project::open(&dir),
            Err(ProjectError::TooLarge(_))
        ));
    }

    #[test]
    fn the_first_saved_level_becomes_the_start_level_and_unknown_fields_stay() {
        let dir = temp_dir("start");
        put(
            &dir,
            r#"{"version": 1, "name": "Mine", "author": {"id": 7}, "actions": {"go": ["W", "Up"]}}"#,
        );
        set_start_level_if_none(&dir, "main").expect("set");
        set_start_level_if_none(&dir, "second").expect("kept");
        let project = Project::open(&dir).expect("opens");
        assert_eq!(project.name, "Mine");
        let keys = ["W", "Up"].map(String::from).to_vec();
        assert_eq!(project.actions, [("go".to_string(), keys)]);
        assert_eq!(
            project.start_file(),
            Some(dir.join("levels").join("main.json"))
        );
        let text = fs::read_to_string(dir.join(FILE_NAME)).expect("there");
        let value: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(value["author"]["id"], 7);
        assert!(!dir.join(TEMPORARY).exists());
    }

    #[test]
    fn keys_that_are_no_list_are_an_error_with_the_action() {
        let dir = temp_dir("actions");
        for keys in [r#""Space""#, "5", "[5]", "null"] {
            put(
                &dir,
                &format!(r#"{{"version": 1, "name": "a", "actions": {{"jump": {keys}}}}}"#),
            );
            let error = Project::open(&dir).expect_err(keys);
            assert!(error.to_string().contains("the action `jump`"), "{error}");
        }
    }

    #[test]
    fn a_project_has_its_own_levels_and_content() {
        let dir = temp_dir("folders");
        let project = Project::create(&dir).expect("made");
        let program = Folders::beside(PathBuf::from("root").join("assets"));
        let folders = project.folders(program.clone());
        assert_eq!(folders.assets, program.assets);
        assert_eq!(folders.editor_settings, program.editor_settings);
        assert_eq!(folders.scenes, Some(dir.join("levels")));
        assert_eq!(folders.content_assets(), Some(&dir.join("assets")));
    }
}
