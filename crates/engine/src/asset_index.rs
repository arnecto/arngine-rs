//! An index of the game's files: what is under the `assets` and the `scenes` folder, kept up
//! to date while they change, and a few facts about each model. Read-only; no UI types.
//!
//! Everything slow happens off the caller's thread: `watch` scans and watches the folders,
//! and loads the models one at a time. `AssetIndex` only takes what has arrived.
//!
//! Links (symbolic links and Windows junctions) are not listed or followed, so nothing
//! outside the folders gets in.

mod watch;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use glam::Vec3;

use crate::assets::Folders;
use crate::level;
use crate::log;
use crate::map;
use crate::model::Model;

/// What the two top folders are called in the paths of the index.
pub(crate) const ASSETS: &str = "assets";
pub(crate) const SCENES: &str = level::DIR_NAME;
/// Entries and folder depth of one scan, so that a huge or odd tree does not take forever.
const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Model,
    Texture,
    Sound,
    /// A scene file that can be opened by its name.
    Level,
    Other,
}

/// One file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// `assets/...` or `scenes/...`, with `/`.
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    /// Changes when the file does, and for a `.gltf` when a file it could refer to does.
    pub stamp: u64,
}

impl Entry {
    /// The file name.
    pub(crate) fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// The folders that are indexed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Roots {
    pub assets: Option<PathBuf>,
    pub scenes: Option<PathBuf>,
}

impl Roots {
    pub(crate) fn of(folders: &Folders) -> Self {
        Self {
            assets: folders.content_assets().cloned(),
            scenes: folders.scenes.clone(),
        }
    }

    /// Those that are given, each with its name in the paths.
    fn named(&self) -> impl Iterator<Item = (&'static str, &Path)> {
        [
            (ASSETS, self.assets.as_deref()),
            (SCENES, self.scenes.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, path)| Some((name, path?)))
    }

    /// The file that `path` of the index names. `None` for anything that is not a file
    /// inside one of the folders, links included.
    pub(crate) fn resolve(&self, path: &str) -> Option<PathBuf> {
        let (top, rest) = path.split_once('/')?;
        let (_, root) = self.named().find(|(name, _)| *name == top)?;
        let rest = Path::new(rest);
        if !rest
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return None;
        }
        let file = root.join(rest);
        let real = fs::canonicalize(&file).ok()?;
        let inside = real.starts_with(fs::canonicalize(root).ok()?);
        (inside && real.is_file()).then_some(file)
    }
}

/// What one scan found.
#[derive(Debug, Default)]
pub(crate) struct Scan {
    /// Sorted by path, not minding capitals; the same on every system.
    pub entries: Vec<Entry>,
    /// What could not be read, a line each.
    pub problems: Vec<String>,
}

/// Reads the folders. Never fails: what cannot be read is a line in `problems`.
pub(crate) fn scan(roots: &Roots) -> Scan {
    let mut scan = Scan::default();
    for (name, root) in roots.named() {
        if !root.is_dir() {
            // A game without a saved scene has no folder for them yet.
            if name != SCENES || root.exists() {
                scan.problems
                    .push(format!("there is no folder {}", root.display()));
            }
            continue;
        }
        walk(root, name, 0, &mut scan);
    }
    stamp_references(&mut scan.entries);
    scan.entries
        .sort_by_cached_key(|entry| (entry.path.to_lowercase(), entry.path.clone()));
    scan
}

fn walk(folder: &Path, prefix: &str, depth: usize, scan: &mut Scan) {
    let cannot = |error: std::io::Error| format!("cannot read {}: {error}", folder.display());
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return scan.problems.push(cannot(error)),
    };
    for entry in entries {
        if scan.entries.len() >= MAX_ENTRIES {
            let line = format!("more than {MAX_ENTRIES} files; the rest is not listed");
            if !scan.problems.contains(&line) {
                scan.problems.push(line);
            }
            return;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                scan.problems.push(cannot(error));
                continue;
            }
        };
        let path = entry.path();
        let Ok(name) = entry.file_name().into_string() else {
            scan.problems
                .push(format!("not listed, not a text name: {}", path.display()));
            continue;
        };
        // Neither call follows a link.
        let (kind, metadata) = match (entry.file_type(), entry.metadata()) {
            (Ok(kind), Ok(metadata)) => (kind, metadata),
            (Err(error), _) | (_, Err(error)) => {
                scan.problems
                    .push(format!("cannot read {}: {error}", path.display()));
                continue;
            }
        };
        if kind.is_symlink() {
            continue;
        }
        let relative = format!("{prefix}/{name}");
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, &relative, depth + 1, scan);
            } else {
                scan.problems
                    .push(format!("too deep, not listed: {}", path.display()));
            }
        } else if kind.is_file() {
            let mut hasher = DefaultHasher::new();
            (&relative, metadata.len(), metadata.modified().ok()).hash(&mut hasher);
            scan.entries.push(Entry {
                kind: kind_of(&relative),
                path: relative,
                size: metadata.len(),
                stamp: hasher.finish(),
            });
        }
    }
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase)
}

/// The kind of the file at `path` of the index.
fn kind_of(path: &str) -> Kind {
    match extension(path).as_str() {
        "glb" | "gltf" => Kind::Model,
        "png" | "jpg" | "jpeg" => Kind::Texture,
        "wav" => Kind::Sound,
        _ if level_name(path).is_some() => Kind::Level,
        _ => Kind::Other,
    }
}

/// The name under which the toolbar's Open would list the file at `path`: a `.json` directly
/// in the scenes folder whose name a scene can have.
pub(crate) fn level_name(path: &str) -> Option<&str> {
    let file = path.strip_prefix(SCENES)?.strip_prefix('/')?;
    let stem = file.strip_suffix(".json")?;
    (level::plain_name(stem).ok()? == stem).then_some(stem)
}

/// A `.gltf` refers to buffers and pictures in its folder or below: its stamp takes theirs
/// in, so that it is read again when one of them changes or appears.
fn stamp_references(entries: &mut [Entry]) {
    let mut folders: HashMap<String, u64> = HashMap::new();
    for entry in entries.iter() {
        if matches!(
            extension(&entry.path).as_str(),
            "bin" | "png" | "jpg" | "jpeg"
        ) {
            let mut folder = entry.path.as_str();
            while let Some((above, _)) = folder.rsplit_once('/') {
                let sum = folders.entry(above.to_string()).or_default();
                *sum = sum.wrapping_add(entry.stamp);
                folder = above;
            }
        }
    }
    for entry in entries {
        if extension(&entry.path) == "gltf"
            && let Some((folder, _)) = entry.path.rsplit_once('/')
            && let Some(sum) = folders.get(folder)
        {
            entry.stamp = entry.stamp.wrapping_add(sum.rotate_left(1));
        }
    }
}

/// What is kept of a model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Facts {
    /// Of what is drawn, as placed by the nodes.
    pub triangles: usize,
    /// Triangles that are only there to collide with.
    pub collision: usize,
    /// Of the box around what is drawn, in metres; `None` without a triangle.
    pub size: Option<Vec3>,
    /// `None` if nothing in it says that it is a map.
    pub map: Option<MapFacts>,
    pub warnings: Vec<String>,
}

/// How many of each a map has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MapFacts {
    pub starts: usize,
    pub zones: usize,
}

impl Facts {
    pub(crate) fn of(model: Model) -> Self {
        let triangles = |only_collide: bool| {
            model
                .nodes
                .iter()
                .filter(|node| node.only_collides() == only_collide)
                .filter_map(|node| model.meshes.get(node.mesh?))
                .flat_map(|mesh| &mesh.primitives)
                .map(|primitive| primitive.indices.len() / 3)
                .sum()
        };
        let [starts, zones] = map::count(&model.nodes);
        Self {
            triangles: triangles(false),
            collision: triangles(true),
            map: (starts + zones > 0).then_some(MapFacts { starts, zones }),
            size: model.bounds.map(|bounds| bounds.max - bounds.min),
            warnings: model.warnings,
        }
    }
}

/// The facts of a model, or why it does not load.
pub(crate) type ModelState = Result<Facts, String>;

/// What the threads of `watch` send.
#[derive(Debug)]
pub(crate) enum Update {
    Files(Vec<Entry>),
    Model {
        path: String,
        stamp: u64,
        state: ModelState,
    },
}

/// The index as the caller's thread knows it. Nothing runs before `start`.
#[derive(Debug, Default)]
pub(crate) struct AssetIndex {
    roots: Roots,
    entries: Vec<Entry>,
    /// By path, with the stamp of the file they were read from.
    models: HashMap<String, (u64, ModelState)>,
    /// Changes with every new list of files.
    revision: u64,
    started: bool,
    updates: Option<Receiver<Update>>,
    /// Ends the threads when dropped.
    watcher: Option<watch::Handle>,
}

impl AssetIndex {
    pub(crate) fn new(roots: Roots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    pub(crate) fn roots(&self) -> &Roots {
        &self.roots
    }

    /// Starts to scan and watch, once. Returns at once.
    pub(crate) fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let (sender, updates) = mpsc::channel();
        match watch::start(self.roots.clone(), sender) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                self.updates = Some(updates);
            }
            Err(error) => log::error("assets", format_args!("cannot list the files: {error}")),
        }
    }

    /// Takes what has arrived; does not wait and, with nothing there, does not allocate.
    pub(crate) fn poll(&mut self) {
        loop {
            let Some(Ok(update)) = self.updates.as_ref().map(Receiver::try_recv) else {
                return;
            };
            self.apply(update);
        }
    }

    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Files(entries) => {
                self.entries = entries;
                let paths: HashSet<&str> = self.entries.iter().map(|e| e.path.as_str()).collect();
                self.models.retain(|path, _| paths.contains(path.as_str()));
                self.revision += 1;
            }
            Update::Model { path, stamp, state } => {
                self.models.insert(path, (stamp, state));
            }
        }
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// What is known of the model `entry` as it is now; `None` while it is being read.
    pub(crate) fn model(&self, entry: &Entry) -> Option<&ModelState> {
        let (stamp, state) = self.models.get(&entry.path)?;
        (*stamp == entry.stamp).then_some(state)
    }

    /// An index of `roots` as it is now, which does not watch them.
    #[cfg(test)]
    pub(crate) fn scanned(roots: Roots) -> Self {
        let mut index = Self::new(roots);
        index.started = true;
        index.rescan();
        index
    }

    #[cfg(test)]
    pub(crate) fn rescan(&mut self) {
        let entries = scan(&self.roots).entries;
        self.apply(Update::Files(entries));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A new folder with empty `assets` and `scenes`, removed when dropped.
    pub(crate) struct Temp(pub PathBuf);

    impl Temp {
        pub(crate) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("arngine-asset-index-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            for folder in [ASSETS, SCENES] {
                fs::create_dir_all(dir.join(folder)).expect("creates");
            }
            Self(dir)
        }

        pub(crate) fn write(&self, path: &str, content: &[u8]) {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().expect("in a folder")).expect("creates");
            fs::write(file, content).expect("writes");
        }

        pub(crate) fn roots(&self) -> Roots {
            Roots {
                assets: Some(self.0.join(ASSETS)),
                scenes: Some(self.0.join(SCENES)),
            }
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn listed(temp: &Temp) -> Vec<(String, Kind, u64)> {
        let entries = scan(&temp.roots()).entries.into_iter();
        entries.map(|e| (e.path, e.kind, e.size)).collect()
    }

    fn row(path: &str, kind: Kind, size: u64) -> (String, Kind, u64) {
        (path.to_string(), kind, size)
    }

    #[test]
    fn files_are_listed_by_kind_in_one_order_and_follow_changes() {
        let temp = Temp::new("kinds");
        temp.write("assets/models/b.GLB", b"12");
        temp.write("assets/models/a.gltf", b"1");
        temp.write("assets/sounds/s.wav", b"123");
        temp.write("assets/Textures/t.png", b"");
        temp.write("assets/textures2/u.jpeg", b"");
        temp.write("assets/data.json", b"");
        temp.write("scenes/yard.json", b"{}");
        temp.write("scenes/my yard.json", b"");
        temp.write("scenes/old/deep.json", b"");
        let expected = [
            row("assets/data.json", Kind::Other, 0),
            row("assets/models/a.gltf", Kind::Model, 1),
            row("assets/models/b.GLB", Kind::Model, 2),
            row("assets/sounds/s.wav", Kind::Sound, 3),
            row("assets/Textures/t.png", Kind::Texture, 0),
            row("assets/textures2/u.jpeg", Kind::Texture, 0),
            row("scenes/my yard.json", Kind::Other, 0),
            row("scenes/old/deep.json", Kind::Other, 0),
            row("scenes/yard.json", Kind::Level, 2),
        ];
        assert_eq!(listed(&temp), expected);

        let mut index = AssetIndex::scanned(temp.roots());
        fs::rename(
            temp.0.join("assets/sounds/s.wav"),
            temp.0.join("assets/sounds/z.wav"),
        )
        .expect("renames");
        fs::remove_file(temp.0.join("assets/data.json")).expect("removes");
        temp.write("assets/new.txt", b"1234");
        index.rescan();
        let paths: Vec<&str> = index.entries().iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"assets/sounds/z.wav"), "{paths:?}");
        assert!(!paths.contains(&"assets/sounds/s.wav"), "{paths:?}");
        assert!(!paths.contains(&"assets/data.json"), "{paths:?}");
        assert!(paths.contains(&"assets/new.txt"), "{paths:?}");
    }

    #[test]
    fn a_missing_folder_is_a_line_and_only_the_scenes_may_be_missing() {
        let temp = Temp::new("missing");
        fs::remove_dir(temp.0.join(SCENES)).expect("removes");
        assert!(scan(&temp.roots()).problems.is_empty());
        fs::remove_dir(temp.0.join(ASSETS)).expect("removes");
        let found = scan(&temp.roots());
        assert!(found.entries.is_empty());
        assert_eq!(found.problems.len(), 1);
    }

    #[test]
    fn a_gltf_is_read_again_when_a_file_beside_it_changes() {
        let temp = Temp::new("references");
        temp.write("assets/m/a.gltf", b"1");
        temp.write("assets/m/b.glb", b"1");
        let stamps = |temp: &Temp| -> Vec<u64> {
            let entries = scan(&temp.roots()).entries;
            let models = entries.iter().filter(|e| e.kind == Kind::Model);
            models.map(|e| e.stamp).collect()
        };
        let before = stamps(&temp);
        temp.write("assets/m/a.bin", b"1");
        let after = stamps(&temp);
        assert_ne!(before[0], after[0]);
        assert_eq!(before[1], after[1]);
    }

    #[test]
    fn facts_of_an_older_file_are_not_shown() {
        let temp = Temp::new("facts");
        temp.write("assets/a.glb", b"1");
        let mut index = AssetIndex::scanned(temp.roots());
        let entry = index.entries()[0].clone();
        assert_eq!(index.model(&entry), None);
        index.apply(Update::Model {
            path: entry.path.clone(),
            stamp: entry.stamp,
            state: Err("broken".to_string()),
        });
        assert!(index.model(&entry).is_some_and(Result::is_err));
        temp.write("assets/a.glb", b"123");
        index.rescan();
        let entry = index.entries()[0].clone();
        assert_eq!(index.model(&entry), None);
    }

    /// A link to the folder `target` at `link`; a junction where links need a privilege.
    fn link_folder(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link).is_ok()
                || std::process::Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .args([link, target])
                    .output()
                    .is_ok_and(|output| output.status.success())
        }
    }

    #[test]
    fn links_and_paths_that_lead_outside_are_refused() {
        let temp = Temp::new("links");
        temp.write("outside/secret.wav", b"1");
        temp.write("assets/in.wav", b"1");
        // Part by part: `mklink` takes a `/` for the start of a switch.
        let link = temp.0.join("assets").join("out");
        assert!(link_folder(&temp.0.join("outside"), &link), "no link made");
        let paths: Vec<String> = listed(&temp).into_iter().map(|e| e.0).collect();
        assert_eq!(paths, ["assets/in.wav"]);
        let roots = temp.roots();
        assert!(roots.resolve("assets/in.wav").is_some());
        for path in [
            "assets/out/secret.wav",
            "assets/../outside/secret.wav",
            "scenes/../assets/in.wav",
            "outside/secret.wav",
            "assets",
            "assets/",
        ] {
            assert_eq!(roots.resolve(path), None, "{path}");
        }
        // The link goes before the folder, so that nothing is removed through it.
        let _ = fs::remove_dir(&link).or_else(|_| fs::remove_file(&link));
    }
}
