//! What the editor's Settings menu chooses, and the file that remembers it between runs
//! (`editor_settings.json` next to `scenes/`; `docs/PLAN_EDITOR.md` 3.4). It is no part
//! of undo, of scenes or of the simulation's hashes. No UI types.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file's name.
pub(crate) const FILE_NAME: &str = "editor_settings.json";
/// The only version there is.
const VERSION: u32 = 1;

/// How the panels are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PanelLayout {
    /// Panels along the edges of the window.
    #[default]
    Docked,
    /// Cards over the 3D view.
    Float,
}

/// The colours of the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ThemeName {
    #[default]
    Graphite,
    Slate,
    Light,
}

/// The chosen settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    pub layout: PanelLayout,
    pub theme: ThemeName,
    /// Gizmo drags move in steps.
    pub snap: bool,
    /// The console is emptied when the scene is played.
    pub clear_on_play: bool,
}

/// The file. Keys that later versions of the editor add are passed over; a missing
/// setting has its default.
#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    layout: PanelLayout,
    #[serde(default)]
    theme: ThemeName,
    #[serde(default)]
    snap: bool,
    #[serde(default)]
    clear_on_play: bool,
}

#[derive(Debug)]
pub(crate) enum SettingsError {
    Io(io::Error),
    Json(serde_json::Error),
    Version(u32),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(out, "{error}"),
            Self::Json(error) => write!(out, "{error}"),
            Self::Version(version) => write!(out, "unknown version {version}"),
        }
    }
}

/// Reads the settings. A missing file gives the defaults.
pub(crate) fn load(path: &Path) -> Result<Settings, SettingsError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(error) => return Err(SettingsError::Io(error)),
    };
    // Read as an object first: serde would also take an array for the struct.
    let object: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&text).map_err(SettingsError::Json)?;
    let stored: Stored = serde_json::from_value(object.into()).map_err(SettingsError::Json)?;
    if stored.version != VERSION {
        return Err(SettingsError::Version(stored.version));
    }
    Ok(Settings {
        layout: stored.layout,
        theme: stored.theme,
        snap: stored.snap,
        clear_on_play: stored.clear_on_play,
    })
}

/// Writes a temporary file and renames it over `path`, so that a failed write leaves the
/// old file.
pub(crate) fn save(path: &Path, settings: Settings) -> Result<(), SettingsError> {
    let stored = Stored {
        version: VERSION,
        layout: settings.layout,
        theme: settings.theme,
        snap: settings.snap,
        clear_on_play: settings.clear_on_play,
    };
    let text = serde_json::to_string_pretty(&stored).map_err(SettingsError::Json)?;
    let temporary = path.with_extension("json.tmp");
    let written = File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // Best effort: the temporary file may not even exist.
        let _ = fs::remove_file(&temporary);
    }
    written.map_err(SettingsError::Io)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A fresh, empty directory outside the repository for one test.
    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "arngine-settings-test-{test}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn saved_settings_load_again() {
        let dir = temp_dir("round-trip");
        let path = dir.join(FILE_NAME);
        for layout in [PanelLayout::Docked, PanelLayout::Float] {
            for theme in [ThemeName::Graphite, ThemeName::Slate, ThemeName::Light] {
                let snap = theme == ThemeName::Slate;
                let settings = Settings {
                    layout,
                    theme,
                    snap,
                    clear_on_play: !snap,
                };
                save(&path, settings).expect("saves");
                assert_eq!(load(&path).expect("loads"), settings);
            }
        }
        let text = fs::read_to_string(&path).expect("reads");
        assert!(text.contains("\"version\": 1") && text.contains("\"float\""));
        assert!(!dir.join("editor_settings.json.tmp").exists());
        // A temporary file that cannot be made (a directory has its name) keeps the old.
        fs::create_dir(dir.join("editor_settings.json.tmp")).expect("blocks");
        assert!(save(&path, Settings::default()).is_err());
        assert_eq!(fs::read_to_string(&path).expect("reads"), text);
        fs::remove_dir_all(dir).expect("cleans up");
    }

    #[test]
    fn a_missing_file_means_the_defaults() {
        let dir = temp_dir("missing");
        let loaded = load(&dir.join(FILE_NAME)).expect("no error");
        assert_eq!(loaded, Settings::default());
        fs::remove_dir_all(dir).expect("cleans up");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let dir = temp_dir("broken");
        let path = dir.join(FILE_NAME);
        for text in [
            "",
            "{",
            "[1]",
            "{\"layout\": \"docked\"}",
            "{\"version\": 2}",
            "{\"version\": 1, \"theme\": \"pink\"}",
        ] {
            fs::write(&path, text).expect("writes");
            assert!(load(&path).is_err(), "{text}");
        }
        // Keys of later versions are passed over, and a file without `snap` or
        // `clear_on_play` has them off.
        fs::write(&path, "{\"version\": 1, \"other\": 3}").expect("writes");
        assert_eq!(load(&path).expect("loads"), Settings::default());
        fs::write(&path, "{\"version\": 1, \"snap\": true}").expect("writes");
        assert!(load(&path).expect("loads").snap);
        // A file from before the console.
        let old = "{\"version\": 1, \"layout\": \"float\", \"theme\": \"slate\", \"snap\": true}";
        fs::write(&path, old).expect("writes");
        let loaded = load(&path).expect("loads");
        assert_eq!(loaded.layout, PanelLayout::Float);
        assert!(!loaded.clear_on_play);
        fs::remove_dir_all(dir).expect("cleans up");
    }
}
