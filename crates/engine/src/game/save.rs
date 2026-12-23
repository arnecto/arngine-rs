//! The progress that a game keeps from one run to the next: values by name, in one file of
//! the user's profile.
//!
//! The file is `save.json`: `{ "version": 1, "values": { "best": 12.0, "level": "yard" } }`.
//! It is written to a temporary file that then replaces it. A file that cannot be used
//! (broken, too large, of a newer version) is reported; the game begins without it, and
//! before anything is written it is renamed to `save.kept-<n>.json`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hash::Fnv1a64;
use crate::log;

const FILE: &str = "save.json";
const TEMPORARY: &str = "save.json.tmp";
/// Between the profile's folder of data and that of the game.
const PARENT: &str = "arngine";
const VERSION: u64 = 1;
/// With the limits below no save that a game can make is as large.
const MAX_FILE_BYTES: u64 = 1 << 20;
const MAX_VALUES: usize = 256;
const MAX_KEY_BYTES: usize = 64;
const MAX_TEXT_BYTES: usize = 512;
/// How many unusable files are kept before nothing is written any more.
const MAX_KEPT: u32 = 99;
/// Of the game's name in the name of its folder.
const MAX_FOLDER_CHARS: usize = 48;

/// One saved value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SaveValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl SaveValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
}

macro_rules! numbers {
    ($($number:ty),*) => {
        $(impl From<$number> for SaveValue {
            fn from(value: $number) -> Self {
                Self::Number(value.into())
            }
        })*
    };
}
numbers!(f64, f32, i32, u32);

impl From<bool> for SaveValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for SaveValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for SaveValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveFile {
    version: u64,
    values: BTreeMap<String, SaveValue>,
}

/// Where the values are written.
#[derive(Default)]
enum Target {
    /// Only for this run (a game without a window that was given no folder).
    #[default]
    Memory,
    Folder(PathBuf),
    /// There is no folder to write to; why.
    Nowhere(&'static str),
}

#[derive(Default)]
pub(super) struct Save {
    target: Target,
    values: BTreeMap<String, SaveValue>,
    /// Changed since the last writing.
    changed: bool,
    /// There is a file that was not read: it is renamed before the first writing.
    keep_old: bool,
}

impl Save {
    /// The save of `folder`, and what there is to tell the user about it.
    pub(super) fn open(folder: PathBuf) -> (Self, Option<String>) {
        let path = folder.join(FILE);
        let (values, keep_old, told) = match read(&path) {
            Ok(Some(values)) => (values, false, None),
            Ok(None) => {
                let told = format!("info: no saved progress yet ({})", path.display());
                (BTreeMap::new(), false, Some(told))
            }
            Err(why) => {
                let told = format!(
                    "error: saved progress {}: {why}; the game begins without it and the file \
                     is kept",
                    path.display()
                );
                (BTreeMap::new(), true, Some(told))
            }
        };
        let save = Self {
            target: Target::Folder(folder),
            values,
            changed: false,
            keep_old,
        };
        (save, told)
    }

    /// The save of the game called `name` in the user's profile.
    pub(super) fn of_profile(name: &str) -> (Self, Option<String>) {
        match profile_folder(cfg!(windows), name, |key| std::env::var_os(key)) {
            Some(folder) => Self::open(folder),
            None => {
                let why = "there is no folder of the user's profile (APPDATA, or HOME)";
                let mut save = Self::default();
                save.target = Target::Nowhere(why);
                (
                    save,
                    Some(format!("error: progress cannot be saved: {why}")),
                )
            }
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<SaveValue> {
        self.values.get(key).cloned()
    }

    pub(super) fn set(&mut self, key: &str, value: SaveValue) -> Result<(), String> {
        check(key, &value)?;
        if self.values.get(key) == Some(&value) {
            return Ok(());
        }
        if self.values.len() == MAX_VALUES && !self.values.contains_key(key) {
            return Err(format!("more than {MAX_VALUES} saved values"));
        }
        self.values.insert(key.to_string(), value);
        self.changed = true;
        Ok(())
    }

    pub(super) fn remove(&mut self, key: &str) {
        self.changed |= self.values.remove(key).is_some();
    }

    /// Writes what has changed. On an error the file is as it was.
    pub(super) fn write(&mut self) -> Result<(), String> {
        if !self.changed {
            return Ok(());
        }
        let folder = match &self.target {
            Target::Memory => return Ok(()),
            Target::Nowhere(why) => return Err((*why).to_string()),
            Target::Folder(folder) => folder,
        };
        let failed = |step: &str, error: io::Error| {
            format!("saved progress in {}: {step}: {error}", folder.display())
        };
        fs::create_dir_all(folder).map_err(|e| failed("cannot make the folder", e))?;
        let path = folder.join(FILE);
        if self.keep_old {
            keep(folder, &path).map_err(|e| failed("cannot keep the old file", e))?;
            self.keep_old = false;
        }
        let file = SaveFile {
            version: VERSION,
            values: std::mem::take(&mut self.values),
        };
        let text = serde_json::to_vec_pretty(&file);
        self.values = file.values;
        let text = text.map_err(|e| failed("cannot write the values", e.into()))?;
        let temporary = folder.join(TEMPORARY);
        let written = write_synced(&temporary, &text)
            .map_err(|e| failed("cannot write the temporary file", e))
            .and_then(|()| {
                fs::rename(&temporary, &path).map_err(|e| failed("cannot replace the file", e))
            });
        match written {
            Ok(()) => self.changed = false,
            // Best effort: the temporary file may not even exist.
            Err(_) => drop(fs::remove_file(&temporary)),
        }
        written
    }

    /// `write` for when there is nobody to give the error to.
    pub(super) fn write_or_report(&mut self) {
        if let Err(error) = self.write() {
            log::error("save", &error);
        }
    }
}

/// What a game has not written is written when the program ends.
impl Drop for Save {
    fn drop(&mut self) {
        self.write_or_report();
    }
}

fn check(key: &str, value: &SaveValue) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(format!(
            "the name of a saved value has 1 to {MAX_KEY_BYTES} bytes"
        ));
    }
    match value {
        SaveValue::Number(number) if !number.is_finite() => {
            Err(format!("saved value \"{key}\": {number} cannot be saved"))
        }
        SaveValue::Text(text) if text.len() > MAX_TEXT_BYTES => Err(format!(
            "saved value \"{key}\": a text has at most {MAX_TEXT_BYTES} bytes"
        )),
        _ => Ok(()),
    }
}

/// The values of the file; `None` if there is no file.
fn read(path: &Path) -> Result<Option<BTreeMap<String, SaveValue>>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot open the file: {error}")),
    };
    let mut text = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut text)
        .map_err(|error| format!("cannot read the file: {error}"))?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("the file is larger than {MAX_FILE_BYTES} bytes"));
    }
    let broken = |error: serde_json::Error| format!("the file is broken: {error}");
    let json: serde_json::Value = serde_json::from_slice(&text).map_err(broken)?;
    let version = json.get("version").and_then(serde_json::Value::as_u64);
    if version.is_some_and(|version| version > VERSION) {
        return Err("a newer version of the program has written it".to_string());
    }
    let saved: SaveFile = serde_json::from_value(json).map_err(broken)?;
    if saved.version != VERSION {
        return Err(format!("there is no version {}", saved.version));
    }
    if saved.values.len() > MAX_VALUES {
        return Err(format!("more than {MAX_VALUES} values"));
    }
    for (key, value) in &saved.values {
        check(key, value)?;
    }
    Ok(Some(saved.values))
}

/// Renames the file at `path` to the first free name of a kept one.
fn keep(folder: &Path, path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    let free = (1..=MAX_KEPT)
        .map(|n| folder.join(format!("save.kept-{n}.json")))
        .find(|kept| fs::symlink_metadata(kept).is_err());
    let free = free.ok_or_else(|| io::Error::other("too many kept files"))?;
    fs::rename(path, &free)?;
    log::info(
        "save",
        format_args!("the old save is kept as {}", free.display()),
    );
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// The folder for the game called `name`: `<APPDATA>/arngine/<name>` on Windows, else
/// `<XDG_DATA_HOME or HOME/.local/share>/arngine/<name>`. `None` without those variables.
fn profile_folder(
    windows: bool,
    name: &str,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    // A relative path would depend on where the program was started.
    let folder = |key| {
        variable(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let data = if windows {
        folder("APPDATA")?
    } else {
        folder("XDG_DATA_HOME").or_else(|| Some(folder("HOME")?.join(".local/share")))?
    };
    Some(data.join(PARENT).join(folder_name(name)))
}

/// The name of a game as one plain folder name. Letters, digits, spaces, `-` and `_` stay;
/// whatever else there is becomes `_`, so no name leads out of the folder. A name that had
/// to be changed gets its hash, so that two games do not share a folder.
fn folder_name(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let kept: String = name
        .chars()
        .take(MAX_FOLDER_CHARS)
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    let kept = kept.trim();
    let upper = kept.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if kept == name && !kept.is_empty() && !device {
        return name.to_string();
    }
    let mut hash = Fnv1a64::new();
    hash.write(name.as_bytes());
    format!("{kept}-{:016x}", hash.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test, never one of the user's profile.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("engine-save-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn values(save: &Save) -> Vec<(&str, &SaveValue)> {
        save.values.iter().map(|(k, v)| (k.as_str(), v)).collect()
    }

    #[test]
    fn a_missing_save_is_empty_and_what_is_written_is_read_again() {
        let dir = scratch("round");
        let (mut save, told) = Save::open(dir.clone());
        assert!(told.expect("told").starts_with("info:"));
        assert!(values(&save).is_empty());
        // Nothing changed: nothing is made.
        save.write().expect("nothing to do");
        assert!(!dir.exists());
        save.set("best", 0.1.into()).expect("good");
        save.set("level", "yard".into()).expect("good");
        save.set("done", true.into()).expect("good");
        save.set("gone", 1.into()).expect("good");
        save.remove("gone");
        save.write().expect("written");
        assert!(!dir.join(TEMPORARY).exists());
        let (again, told) = Save::open(dir.clone());
        assert_eq!(told, None);
        assert_eq!(values(&again), values(&save));
        assert_eq!(again.get("best").and_then(|v| v.as_number()), Some(0.1));
        assert_eq!(again.get("done").and_then(|v| v.as_bool()), Some(true));
        fs::remove_dir_all(dir).expect("removed");
    }

    #[test]
    fn what_is_not_written_is_written_at_the_end() {
        let dir = scratch("end");
        let (mut save, _) = Save::open(dir.clone());
        save.set("best", 3.into()).expect("good");
        drop(save);
        let (again, _) = Save::open(dir.clone());
        assert_eq!(again.get("best"), Some(SaveValue::Number(3.0)));
        fs::remove_dir_all(dir).expect("removed");
    }

    #[test]
    fn an_unusable_file_is_told_and_kept() {
        let oversized = " ".repeat(MAX_FILE_BYTES as usize + 1);
        let long = format!(
            "{{\"version\":1,\"values\":{{\"a\":\"{}\"}}}}",
            "x".repeat(MAX_TEXT_BYTES + 1)
        );
        let cases = [
            ("not json at all", "broken"),
            ("", "broken"),
            ("{\"version\":1}", "broken"),
            ("{\"version\":1,\"values\":{\"a\":[1]}}", "broken"),
            ("{\"version\":0,\"values\":{}}", "no version 0"),
            ("{\"version\":2,\"more\":1}", "newer version"),
            (oversized.as_str(), "larger than"),
            (long.as_str(), "at most"),
        ];
        let dir = scratch("broken");
        fs::create_dir_all(&dir).expect("made");
        for (number, (text, why)) in cases.iter().enumerate() {
            fs::write(dir.join(FILE), text).expect("written");
            let (mut save, told) = Save::open(dir.clone());
            let told = told.expect("told");
            assert!(told.starts_with("error:") && told.contains(why), "{told}");
            assert!(values(&save).is_empty());
            // Reading alone touches nothing.
            save.write().expect("nothing to do");
            assert_eq!(&fs::read_to_string(dir.join(FILE)).expect("there"), text);
            save.set("best", 1.into()).expect("good");
            save.write().expect("written");
            let kept = dir.join(format!("save.kept-{}.json", number + 1));
            assert_eq!(&fs::read_to_string(kept).expect("kept"), text);
            assert!(Save::open(dir.clone()).1.is_none());
        }
        fs::remove_dir_all(dir).expect("removed");
    }

    #[test]
    fn a_failed_writing_leaves_the_old_file() {
        let dir = scratch("atomic");
        let (mut save, _) = Save::open(dir.clone());
        save.set("best", 1.into()).expect("good");
        save.write().expect("written");
        let before = fs::read(dir.join(FILE)).expect("there");
        // A folder where the temporary file is to be.
        fs::create_dir(dir.join(TEMPORARY)).expect("blocks");
        save.set("best", 2.into()).expect("good");
        let error = save.write().expect_err("blocked");
        assert!(error.contains("temporary"), "{error}");
        assert_eq!(fs::read(dir.join(FILE)).expect("there"), before);
        // It is tried again.
        fs::remove_dir(dir.join(TEMPORARY)).expect("removed");
        save.write().expect("written");
        assert_ne!(fs::read(dir.join(FILE)).expect("there"), before);
        fs::remove_dir_all(dir).expect("removed");
    }

    #[test]
    fn what_a_game_cannot_save_is_an_error() {
        let mut save = Save::default();
        assert!(save.set("", 1.into()).is_err());
        assert!(save.set(&"k".repeat(MAX_KEY_BYTES + 1), 1.into()).is_err());
        assert!(save.set("a", f64::NAN.into()).is_err());
        assert!(save.set("a", f32::INFINITY.into()).is_err());
        assert!(
            save.set("a", "x".repeat(MAX_TEXT_BYTES + 1).into())
                .is_err()
        );
        for index in 0..MAX_VALUES {
            save.set(&index.to_string(), index.to_string().into())
                .expect("there is room");
        }
        assert!(save.set("more", 1.into()).is_err());
        save.set("0", 2.into()).expect("a value that is there");
    }

    #[test]
    fn the_folder_is_in_the_profile_and_no_name_leads_out_of_it() {
        let base = std::env::temp_dir();
        let only = |wanted: &'static str| {
            let base = base.clone();
            move |key: &str| (key == wanted).then(|| base.clone().into_os_string())
        };
        assert_eq!(
            profile_folder(true, "Wreck minute", only("APPDATA")),
            Some(base.join(PARENT).join("Wreck minute"))
        );
        assert_eq!(
            profile_folder(false, "g", only("XDG_DATA_HOME")),
            Some(base.join(PARENT).join("g"))
        );
        assert_eq!(
            profile_folder(false, "g", only("HOME")),
            Some(base.join(".local/share").join(PARENT).join("g"))
        );
        assert_eq!(profile_folder(true, "g", only("HOME")), None);
        let relative = |_: &str| Some(OsString::from("here"));
        assert_eq!(profile_folder(true, "g", relative), None);

        let hostile = [
            "..",
            ".",
            "",
            "  ",
            "../up",
            "a/b",
            "a\\b",
            "C:",
            "C:\\x",
            "nul",
            "COM1",
            "name.",
            "name ",
            "a\0b",
            &"long".repeat(100),
        ];
        let mut names: Vec<String> = hostile.iter().map(|name| folder_name(name)).collect();
        for name in &names {
            assert_eq!(Path::new(name).components().count(), 1, "{name}");
            assert!(!name.contains(['/', '\\', ':', '.', '\0']), "{name}");
            assert!(!name.ends_with(' ') && name.len() <= 70, "{name}");
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), hostile.len());
        assert_ne!(folder_name("a.b"), folder_name("a_b"));
        assert_eq!(folder_name("Гра 2"), "Гра 2");
    }
}
