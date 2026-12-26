//! The files of a game's scripts. Each is read once, so that every start of a level has the same
//! texts, and looked at again when something was saved.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::machine::MAX_FILE_BYTES;

/// The script of a game, in the folder of its scripts.
const MAIN: &str = "main.luau";

/// How a file was found: its text, or why there is none.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    text: Result<Vec<u8>, String>,
    saved: Option<SystemTime>,
}

/// The texts that belong together: that of the main script and of all that it requires.
#[derive(Debug, Default)]
pub(crate) struct Files {
    /// Without one there is only what is in `found`.
    folder: Option<PathBuf>,
    main: String,
    /// By their names in the folder, with `/` between the parts.
    found: BTreeMap<String, Found>,
    /// The names of the functions in the main script have been looked at.
    pub looked_at: bool,
}

impl Files {
    /// Those in `folder`. Nothing is read yet.
    pub fn of_folder(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_path_buf()),
            main: MAIN.to_string(),
            ..Self::default()
        }
    }

    /// One main script that is in no folder.
    pub fn of_text(name: &str, text: &str) -> Self {
        let found = Found {
            text: Ok(text.into()),
            saved: None,
        };
        Self {
            main: name.to_string(),
            found: BTreeMap::from([(name.to_string(), found)]),
            ..Self::default()
        }
    }

    /// The name of the main script.
    pub fn main(&self) -> &str {
        &self.main
    }

    /// The text of a file, as it was when it was first asked for.
    pub fn text(&mut self, file: &str) -> Result<Vec<u8>, String> {
        if let Some(found) = self.found.get(file) {
            return found.text.clone();
        }
        let Some(folder) = &self.folder else {
            return Err("this script is in no folder with others".to_string());
        };
        let found = find(folder, file);
        let text = found.text.clone();
        self.found.insert(file.to_string(), found);
        text
    }

    /// The files as they are now, if one of those that were read has another text. With `saved`
    /// it is enough that one was saved again.
    pub fn changed(&self, saved: bool) -> Option<Self> {
        let folder = self.folder.as_deref()?;
        let differs = |(file, before): (&String, &Found)| {
            let now = find(folder, file);
            now.text != before.text || (saved && now.saved != before.saved)
        };
        let changed = self.found.iter().any(differs);
        changed.then(|| Self::of_folder(folder))
    }
}

fn find(folder: &Path, file: &str) -> Found {
    let path = file.split('/').fold(folder.to_path_buf(), |path, part| {
        // Checked before anything is opened: `join` would follow a whole path anywhere.
        path.join(if is_plain(part) { part } else { "" })
    });
    let text = if file.split('/').all(is_plain) {
        inside(folder, &path, file).and_then(|real| read(&real))
    } else {
        Err(format!(
            "{file:?} is no file of the folder of the scripts; a name is like \"parts/score\""
        ))
    };
    let saved = fs::metadata(&path).and_then(|about| about.modified());
    Found {
        text,
        saved: saved.ok(),
    }
}

/// Whether it is a name and leads nowhere else.
fn is_plain(part: &str) -> bool {
    let special = |c: char| matches!(c, '\\' | ':') || c.is_control();
    !matches!(part, "" | "." | "..") && !part.contains(special)
}

fn failed(path: &Path, error: &io::Error) -> String {
    let other = path.with_extension("lua");
    match error.kind() {
        io::ErrorKind::NotFound if other.exists() => format!(
            "there is no script {}, but one that ends in .lua: a script has to end in .luau",
            path.display()
        ),
        io::ErrorKind::NotFound => format!("there is no script {}", path.display()),
        _ => format!("cannot read {}: {error}", path.display()),
    }
}

/// Where the file really is: `file` of `folder`, in these letters, and not by a link that leads
/// elsewhere. Windows takes `Score` for `score`, which would be two scripts here and an error
/// on Linux.
fn inside(folder: &Path, path: &Path, file: &str) -> Result<PathBuf, String> {
    let real = path.canonicalize().map_err(|error| failed(path, &error))?;
    let folder = folder
        .canonicalize()
        .map_err(|error| failed(path, &error))?;
    let name = real.strip_prefix(&folder).ok().map(|name| {
        let parts: Vec<_> = name.iter().map(|part| part.to_string_lossy()).collect();
        parts.join("/")
    });
    match name {
        Some(name) if name == file => Ok(real),
        Some(name) if name.to_lowercase() == file.to_lowercase() => {
            Err(format!("the script is called {name}, not {file}"))
        }
        _ => Err(format!("{} is a link to another place", path.display())),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let mut text = Vec::new();
    // One byte more than is allowed, for the machine to see that it is too much.
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut text))
        .map_err(|error| failed(path, &error))?;
    // Editors on Windows may put a byte order mark first.
    if text.starts_with(b"\xef\xbb\xbf") {
        text.drain(..3);
    }
    Ok(text)
}
