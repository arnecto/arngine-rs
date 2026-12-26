//! The state of the editor's file panel: the name field, the last result, and what is needed
//! to protect work. No UI types.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    DIR_NAME, LevelError, Passive, io_error, list_levels, load_file, path_in, plain_name, save_file,
};
use crate::editor::{self, EditScene, Editor};
use crate::level::message::Message;
use crate::log;
use crate::sun::Sun;

/// What the name field says of a scene without a name.
const UNNAMED: &str = "untitled";

/// The scene as last loaded or saved, to tell unsaved changes.
#[derive(Debug)]
struct Baseline<L> {
    layout: L,
    passive: Passive,
    sun: Sun,
}

impl<L: Clone> Baseline<L> {
    fn of<S: EditScene<Layout = L>>(scene: &S, sun: Sun) -> Self {
        Self {
            layout: scene.layout().clone(),
            passive: scene.world().passive.clone(),
            sun,
        }
    }
}

/// See the module's description: replacing another file needs a second Save, unsaved changes
/// are shown, and Load can be undone (`Editor::load_level`).
pub struct LevelFiles<S: EditScene> {
    dir: Option<PathBuf>,
    /// The text of the name field.
    pub name: String,
    message: Option<Message>,
    /// The file that Save replaces without asking: the one last loaded or saved here.
    current: Option<String>,
    /// An existing file that Save asked about once; the next Save replaces it.
    confirm: Option<String>,
    baseline: Baseline<S::Layout>,
    /// The levels as `refresh_list` last found them, or why it could not.
    listed: Result<Vec<String>, String>,
    /// The name of a level that was saved, until `take_saved`.
    saved: Option<String>,
}

impl<S: EditScene> LevelFiles<S> {
    /// The panel for a scene that started as `scene` and `sun` show it, with files in `dir`.
    /// `started_from` is the file it was started from, if any: its name fills the field, and
    /// if it is in `dir`, Save may replace it without asking.
    pub fn new(dir: Option<PathBuf>, started_from: Option<&Path>, scene: &S, sun: Sun) -> Self {
        let name = started_from
            .and_then(Path::file_stem)
            .and_then(|stem| stem.to_str())
            .and_then(|stem| plain_name(stem).ok())
            .map(str::to_string);
        let current = match (&dir, started_from, &name) {
            (Some(dir), Some(path), Some(name)) => {
                let given = fs::canonicalize(path).ok();
                let in_dir = fs::canonicalize(path_in(dir, name)).ok();
                (given.is_some() && given == in_dir).then(|| name.clone())
            }
            _ => None,
        };
        Self {
            dir,
            name: name.unwrap_or_else(|| UNNAMED.to_string()),
            message: None,
            current,
            confirm: None,
            baseline: Baseline::of(scene, sun),
            listed: Ok(Vec::new()),
            saved: None,
        }
    }

    /// Looks up which levels are saved; for when the list is about to be shown.
    pub fn refresh_list(&mut self) {
        self.listed = self
            .dir
            .as_deref()
            .ok_or(LevelError::NoLevelsDir)
            .and_then(list_levels)
            .map_err(|error| {
                log::error("scene", format_args!("cannot list the scenes: {error}"));
                error.to_string()
            });
    }

    /// The names found by the last `refresh_list`, or why there are none to show.
    pub fn listed(&self) -> Result<&[String], &str> {
        self.listed.as_deref().map_err(String::as_str)
    }

    /// The name of the level last loaded or saved here.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// The name of a level that was saved since the last call, once.
    pub(crate) fn take_saved(&mut self) -> Option<String> {
        self.saved.take()
    }

    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }

    /// The sun of the level as last loaded or saved; at the start, the one to show.
    pub fn baseline_sun(&self) -> Sun {
        self.baseline.sun
    }

    /// Whether the scene differs from how it was last loaded or saved (or started).
    pub fn unsaved(&self, scene: &S, sun: Sun) -> bool {
        self.baseline.layout != *scene.layout()
            || self.baseline.passive != scene.world().passive
            || self.baseline.sun != sun
    }

    fn report(&mut self, text: String, error: bool) {
        if error {
            log::error("scene", format_args!("{text}"));
        } else {
            log::info("scene", format_args!("{text}"));
        }
        self.message = Some(Message { text, error });
    }

    /// Shows what an action of the editor did, as a file action would.
    pub(crate) fn tell(&mut self, text: String) {
        self.report(text, false);
    }

    /// Shows what is in the log already, as a file action would.
    pub(crate) fn show(&mut self, text: String, error: bool) {
        self.message = Some(Message { text, error });
    }

    /// Gives a scene that is in no file yet, and that nobody has named, the name `name`.
    pub(crate) fn suggest_name(&mut self, name: &str) {
        if self.current.is_none()
            && self.name == UNNAMED
            && let Ok(name) = plain_name(name)
        {
            self.name = name.to_string();
        }
    }

    /// Shows that something the program did for the user failed, as a file action would.
    pub(crate) fn fail(&mut self, text: String) {
        log::error("editor", format_args!("{text}"));
        self.message = Some(Message { text, error: true });
    }

    /// The plain name and the path of the level file `typed` points at.
    fn path_of(&self, typed: &str) -> Result<(String, PathBuf), LevelError> {
        let name = plain_name(typed)?.to_string();
        let dir = self.dir.as_ref().ok_or(LevelError::NoLevelsDir)?;
        let path = path_in(dir, &name);
        Ok((name, path))
    }

    /// What the level folder is called in the messages: its own name.
    pub(crate) fn folder_name(&self) -> &str {
        let name = self.dir.as_deref().and_then(Path::file_name);
        name.and_then(|name| name.to_str()).unwrap_or(DIR_NAME)
    }

    /// Saves the scene under the name in the field. An existing file other than the one
    /// last loaded or saved here is only replaced by a second Save.
    pub fn save(&mut self, scene: &S, sun: Sun) {
        let (name, path) = match self.path_of(&self.name) {
            Ok(target) => target,
            Err(error) => return self.report(format!("cannot save: {error}"), true),
        };
        let shown = format!("{}/{name}.json", self.folder_name());
        let asked = self.confirm.take();
        if path.exists() && self.current.as_ref() != Some(&name) && asked.as_ref() != Some(&name) {
            self.confirm = Some(name);
            return self.report(
                format!("{shown} already exists: Save again to replace it"),
                true,
            );
        }
        let level = editor::capture(scene, sun);
        let saved = self
            .dir
            .as_ref()
            .ok_or(LevelError::NoLevelsDir)
            .and_then(|dir| {
                fs::create_dir_all(dir).map_err(io_error("cannot create the directory"))
            })
            .and_then(|()| save_file(&path, &level, scene.catalog()));
        match saved {
            Ok(()) => {
                self.saved = Some(name.clone());
                self.current = Some(name);
                self.baseline = Baseline::of(scene, sun);
                self.report(format!("saved {shown}"), false);
            }
            Err(error) => self.report(format!("cannot save {shown}: {error}"), true),
        }
    }

    /// Loads the level `name` and puts the name into the field; on any error both stay as
    /// they are. Loading is one undo step (objects, zones and sun).
    pub fn load(&mut self, name: &str, scene: &mut S, editor: &mut Editor<S>, sun: &mut Sun) {
        self.confirm = None;
        let (name, path) = match self.path_of(name) {
            Ok(target) => target,
            Err(error) => return self.report(format!("cannot load: {error}"), true),
        };
        let shown = format!("{}/{name}.json", self.folder_name());
        match load_file(&path, scene.catalog()) {
            Ok(level) => {
                let unsaved = self.unsaved(scene, *sun);
                editor.load_level(scene, &level, sun);
                self.name.clone_from(&name);
                self.current = Some(name);
                self.baseline = Baseline::of(scene, *sun);
                let hint = if unsaved {
                    " (Ctrl+Z brings back the unsaved scene)"
                } else {
                    ""
                };
                let warning = level.unknown.warning();
                let warning = warning.map_or_else(String::new, |text| format!("; {text}"));
                self.report(format!("loaded {shown}{hint}{warning}"), false);
            }
            Err(error) => self.report(format!("cannot load {shown}: {error}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::editor::Spawn;
    use crate::editor::toy::{ADD_BLOCK, ADD_LARGE, Toy};

    #[test]
    fn a_level_of_any_scene_is_saved_and_loaded_and_undone() {
        let name = format!("arngine-level-files-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        let (mut scene, mut sun) = (Toy::default(), Sun::default());
        let mut editor = Editor::default();
        editor.toggle();
        let spawn = Spawn {
            at: Vec3::new(20.0, 0.0, 0.0),
            facing: Vec3::X,
        };
        editor.add(&mut scene, ADD_LARGE, spawn);
        // The directory is made by the first save.
        let mut files = LevelFiles::new(Some(dir.clone()), None, &scene, sun);
        files.name = "yard".to_string();
        files.save(&scene, sun);
        assert_eq!(files.current(), Some("yard"), "{:?}", files.message());
        // The message names the folder the file went to.
        let shown = format!("saved {}/yard.json", files.folder_name());
        assert_eq!(files.message().map(|message| &message.text), Some(&shown));
        assert!(shown.contains("arngine-level-files-"), "{shown}");
        let saved = editor::capture(&scene, sun);
        editor.add(&mut scene, ADD_BLOCK, spawn);
        sun.set_angles(200.0, 30.0);
        assert!(files.unsaved(&scene, sun));
        let changed = editor::capture(&scene, sun);
        files.load("yard", &mut scene, &mut editor, &mut sun);
        assert_eq!(editor::capture(&scene, sun), saved);
        assert!(!files.unsaved(&scene, sun));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(editor::capture(&scene, sun), changed);
        // Another file is only replaced when asked for twice.
        fs::write(path_in(&dir, "other"), "{").expect("writes");
        files.name = "other".to_string();
        files.save(&scene, sun);
        assert!(files.message().is_some_and(|message| message.error));
        files.load("other", &mut scene, &mut editor, &mut sun);
        assert_eq!(editor::capture(&scene, sun), changed);
        for _ in 0..2 {
            files.save(&scene, sun);
        }
        assert!(files.message().is_some_and(|message| !message.error));
        let _ = fs::remove_dir_all(&dir);
    }
}
