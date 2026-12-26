//! Asset hot reload (slice spec section 3.6): file watching, change classification
//! and debouncing.
//!
//! `notify` delivers events on its own thread; they are stamped with their arrival
//! time there, travel through an `mpsc` channel and are drained on the main thread,
//! where all GPU work happens. Stamping on arrival keeps the debounce correct when the
//! main thread polls rarely (slow frames): the quiet period is measured between real
//! events, not between polls. The classification
//! and debounce logic below has no file-system or GPU dependency, so it is unit tested.
//!
//! `FolderWatcher` does the same for the folder of a game (`Program::watch`), of which the
//! engine knows nothing but the names.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::effects::EFFECTS_DIR;
use crate::log;

/// Quiet period after the last change event before a reload runs. Editors often emit
/// several events per save (truncate, write, rename); they are merged into one reload.
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(120);

/// The files a program watches, besides the meshes and textures in `meshes/` and the effect
/// files in `effects/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchList {
    /// Names of its shader files in `shaders/`. A change of one reloads the shaders as a
    /// whole.
    pub shaders: Vec<&'static str>,
    /// Data files of its own, relative to the assets directory; at most `FileSet::MAX`.
    pub files: Vec<PathBuf>,
}

/// A set of `WatchList::files`, by index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileSet(u32);

impl FileSet {
    /// How many files a program can watch.
    pub const MAX: usize = u32::BITS as usize;

    /// The set of the one file at `index`; empty from `MAX` on.
    pub fn one(index: usize) -> Self {
        Self(1_u32.checked_shl(index as u32).unwrap_or(0))
    }

    pub fn contains(self, index: usize) -> bool {
        self.0 & Self::one(index).0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn merge(&mut self, other: FileSet) {
        self.0 |= other.0;
    }
}

/// Which assets a set of events touched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub shader: bool,
    pub mesh: bool,
    /// An image file next to the meshes (a texture the glTF references).
    pub texture: bool,
    /// The program's own files, by their place in `WatchList::files`.
    pub files: FileSet,
    /// An effect file, or the folder of them.
    pub effects: bool,
}

impl Changes {
    pub fn any(self) -> bool {
        self.shader || self.mesh || self.texture || !self.files.is_empty() || self.effects
    }

    fn merge(&mut self, other: Changes) {
        self.shader |= other.shader;
        self.mesh |= other.mesh;
        self.texture |= other.texture;
        self.files.merge(other.files);
        self.effects |= other.effects;
    }
}

/// The files that matter for hot reload, derived from the assets directory.
#[derive(Clone, Debug)]
pub struct WatchedFiles {
    shader_files: Vec<PathBuf>,
    meshes_dir: PathBuf,
    effects_dir: PathBuf,
    files: Vec<PathBuf>,
}

impl WatchedFiles {
    /// The files of `list` in `assets_dir`, and the meshes there.
    pub fn new(assets_dir: &Path, list: &WatchList) -> Self {
        debug_assert!(list.files.len() <= FileSet::MAX);
        Self {
            shader_files: list
                .shaders
                .iter()
                .map(|name| assets_dir.join("shaders").join(name))
                .collect(),
            meshes_dir: assets_dir.join("meshes"),
            effects_dir: assets_dir.join(EFFECTS_DIR),
            files: list
                .files
                .iter()
                .map(|file| assets_dir.join(file))
                .collect(),
        }
    }

    /// Classifies one changed path. A shader is exactly a listed shader file; the mesh is
    /// any glTF, binary buffer or GLB file directly in the meshes directory (a mesh
    /// edit may touch the `.gltf`, its `.bin`, or both). A texture is any PNG or JPEG
    /// file directly in the meshes directory (the images a glTF there references).
    /// A program's data file is exactly the listed path. Other files, such as editor
    /// temporary files, are ignored.
    pub fn classify_path(&self, path: &Path) -> Changes {
        let shader = self.shader_files.iter().any(|file| file == path);
        let in_meshes_dir = path.parent() == Some(self.meshes_dir.as_path());
        let has_extension = |names: &[&str]| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| names.iter().any(|name| ext.eq_ignore_ascii_case(name)))
        };
        let mesh = in_meshes_dir && has_extension(&["gltf", "bin", "glb"]);
        let texture = in_meshes_dir && has_extension(&["png", "jpg", "jpeg"]);
        // The folder too: it may go or come as a whole.
        let effects = path == self.effects_dir
            || (path.parent() == Some(self.effects_dir.as_path()) && has_extension(&["json"]));
        let mut files = FileSet::default();
        for (index, file) in self.files.iter().enumerate() {
            if path == file {
                files.merge(FileSet::one(index));
            }
        }
        Changes {
            shader,
            mesh,
            texture,
            files,
            effects,
        }
    }

    /// Classifies a whole event. Plain access events (open, read) are ignored, because
    /// reloading reads the files and would otherwise trigger itself; a close after
    /// writing counts as a change.
    pub fn classify_event(&self, kind: &EventKind, paths: &[PathBuf]) -> Changes {
        let mut changes = Changes::default();
        if is_change(kind) {
            for path in paths {
                changes.merge(self.classify_path(path));
            }
        }
        changes
    }
}

/// Whether an event can mean that a file is another now. Reading it is none.
fn is_change(kind: &EventKind) -> bool {
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        _ => true,
    }
}

/// Collects changes and releases them once no new change arrived for `DEBOUNCE`.
#[derive(Debug, Default)]
pub(crate) struct Debouncer {
    pending: Changes,
    first_change: Option<Instant>,
    last_change: Option<Instant>,
}

/// A batch of changes ready to be reloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadyChanges {
    pub changes: Changes,
    /// When the first change of this batch was detected (for latency logging).
    pub first_change: Instant,
}

impl Debouncer {
    /// Records changes seen at `now`. Changes that touch nothing are ignored.
    pub(crate) fn record(&mut self, changes: Changes, now: Instant) {
        if !changes.any() {
            return;
        }
        self.pending.merge(changes);
        self.first_change.get_or_insert(now);
        self.last_change = Some(now);
    }

    /// Returns the pending batch once `DEBOUNCE` has passed since the last change
    /// (`now` is the poll time), and resets. Returns `None` while changes are still arriving or nothing is pending.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<ReadyChanges> {
        let (first, last) = (self.first_change?, self.last_change?);
        if now.saturating_duration_since(last) < DEBOUNCE {
            return None;
        }
        let ready = ReadyChanges {
            changes: self.pending,
            first_change: first,
        };
        *self = Self::default();
        Some(ready)
    }
}

/// Watches the assets directory and feeds the debouncer from the main thread.
pub(crate) struct AssetWatcher {
    // Kept alive for as long as events are wanted; dropping it stops watching.
    _watcher: RecommendedWatcher,
    events: Receiver<(Instant, notify::Result<Event>)>,
    files: WatchedFiles,
    debouncer: Debouncer,
    disconnected: bool,
}

impl AssetWatcher {
    /// Starts a recursive watch on `assets_dir` for the files of the running program.
    pub(crate) fn start(assets_dir: &Path, list: &WatchList) -> Result<Self, String> {
        let (sender, events) = mpsc::channel();
        // Runs on the watcher thread. A send fails only after the receiver is gone,
        // i.e. while shutting down, so the result is ignored.
        let handler = move |event: notify::Result<Event>| {
            let _ = sender.send((Instant::now(), event));
        };
        let mut watcher = notify::recommended_watcher(handler)
            .map_err(|e| format!("cannot start the asset watcher: {e}"))?;
        watcher
            .watch(assets_dir, RecursiveMode::Recursive)
            .map_err(|e| format!("cannot watch {}: {e}", assets_dir.display()))?;
        Ok(Self {
            _watcher: watcher,
            events,
            files: WatchedFiles::new(assets_dir, list),
            debouncer: Debouncer::default(),
            disconnected: false,
        })
    }

    /// Drains all queued events without blocking and returns a batch when it is ready
    /// to reload. Watcher errors are logged and otherwise ignored.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<ReadyChanges> {
        while !self.disconnected {
            match self.events.try_recv() {
                Ok((at, Ok(event))) => {
                    let changes = self.files.classify_event(&event.kind, &event.paths);
                    self.debouncer.record(changes, at);
                }
                Ok((_, Err(err))) => log::error("assets", format_args!("asset watcher: {err}")),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    log::error(
                        "assets",
                        format_args!("asset watcher stopped; hot reload is off"),
                    );
                    self.disconnected = true;
                }
            }
        }
        self.debouncer.poll(now)
    }
}

/// How often a watched folder that is not there is looked for.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// The changes in a folder, by the names of the files.
#[derive(Debug, Default)]
struct FolderChanges {
    files: BTreeSet<PathBuf>,
    /// More has changed than there are names for.
    unknown: bool,
    last_change: Option<Instant>,
}

impl FolderChanges {
    /// Records an event in `folder` that arrived at `at`.
    fn record(&mut self, folder: &Path, event: &Event, at: Instant) {
        if event.need_rescan() {
            self.record_unknown(at);
        } else if is_change(&event.kind) {
            for path in &event.paths {
                match path.strip_prefix(folder) {
                    Ok(file) if file != Path::new("") => {
                        self.files.insert(file.to_path_buf());
                    }
                    _ => self.unknown = true,
                }
                self.last_change = Some(at);
            }
        }
    }

    fn record_unknown(&mut self, at: Instant) {
        self.unknown = true;
        self.last_change = Some(at);
    }

    /// The files, once nothing has changed for `DEBOUNCE`; none of them if not all are known.
    fn take(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
        if now.saturating_duration_since(self.last_change?) < DEBOUNCE {
            return None;
        }
        let Self { files, unknown, .. } = std::mem::take(self);
        Some(if unknown {
            Vec::new()
        } else {
            files.into_iter().collect()
        })
    }
}

/// Watches the folder of a game with all that is in it, also one that is made later.
pub(crate) struct FolderWatcher {
    folder: PathBuf,
    watcher: RecommendedWatcher,
    events: Receiver<(Instant, notify::Result<Event>)>,
    changes: FolderChanges,
    /// When to look for the folder, while it is not watched.
    looks_at: Option<Instant>,
    /// That it cannot be watched has been logged.
    told: bool,
}

impl FolderWatcher {
    pub(crate) fn start(folder: &Path) -> Result<Self, String> {
        let failed = |why: &dyn std::fmt::Display| {
            let folder = folder.display();
            format!("cannot watch {folder}: {why}")
        };
        // The events have whole paths, whatever the program was told.
        let folder = std::path::absolute(folder).map_err(|why| failed(&why))?;
        let (sender, events) = mpsc::channel();
        let handler = move |event: notify::Result<Event>| {
            // Fails only while shutting down.
            let _ = sender.send((Instant::now(), event));
        };
        let watcher = notify::recommended_watcher(handler).map_err(|why| failed(&why))?;
        let mut started = Self {
            folder,
            watcher,
            events,
            changes: FolderChanges::default(),
            looks_at: Some(Instant::now()),
            told: false,
        };
        if started.folder.is_dir() {
            started.attach().map_err(|why| failed(&why))?;
        }
        Ok(started)
    }

    fn attach(&mut self) -> notify::Result<()> {
        self.watcher.watch(&self.folder, RecursiveMode::Recursive)?;
        self.looks_at = None;
        Ok(())
    }

    /// The files that have changed, relative to the folder, once they are quiet; an empty
    /// list if it is not known which. Does not wait.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
        while let Ok((at, event)) = self.events.try_recv() {
            let lost = match event {
                Ok(event) => {
                    self.changes.record(&self.folder, &event, at);
                    matches!(event.kind, EventKind::Remove(_)) && event.paths.contains(&self.folder)
                }
                // It ends the watch. Windows tells so of a folder that is being removed, too, and
                // then nothing else may come.
                Err(_) => {
                    self.changes.record_unknown(at);
                    true
                }
            };
            if lost {
                // It fails if the watch has gone with the folder, which is as good.
                let _ = self.watcher.unwatch(&self.folder);
                self.looks_at = Some(now + LOOK_AGAIN);
            }
        }
        if self.looks_at.is_some_and(|at| at <= now) {
            self.looks_at = Some(now + LOOK_AGAIN);
            if self.folder.is_dir() {
                match self.attach() {
                    Ok(()) => {
                        self.told = false;
                        self.changes.record_unknown(now);
                    }
                    Err(why) if !std::mem::replace(&mut self.told, true) => {
                        let folder = self.folder.display();
                        log::error("assets", format_args!("cannot watch {folder}: {why}"));
                    }
                    Err(_) => {}
                }
            }
        }
        self.changes.take(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};

    fn files() -> WatchedFiles {
        let list = WatchList {
            shaders: vec!["mesh.wgsl", "more.wgsl"],
            files: ["one.json", "two.json"]
                .map(|name| Path::new("data").join(name))
                .to_vec(),
        };
        WatchedFiles::new(&Path::new("root").join("assets"), &list)
    }

    fn path(parts: &[&str]) -> PathBuf {
        let mut p = Path::new("root").join("assets");
        for part in parts {
            p = p.join(part);
        }
        p
    }

    const SHADER: Changes = Changes {
        shader: true,
        mesh: false,
        texture: false,
        files: FileSet(0),
        effects: false,
    };
    const MESH: Changes = Changes {
        shader: false,
        mesh: true,
        texture: false,
        files: FileSet(0),
        effects: false,
    };

    #[test]
    fn classify_paths() {
        let f = files();
        assert_eq!(f.classify_path(&path(&["shaders", "mesh.wgsl"])), SHADER);
        assert_eq!(f.classify_path(&path(&["shaders", "more.wgsl"])), SHADER);
        assert!(!f.classify_path(&path(&["shaders", "other.wgsl"])).any());
        assert_eq!(f.classify_path(&path(&["meshes", "slice.gltf"])), MESH);
        assert_eq!(f.classify_path(&path(&["meshes", "slice.bin"])), MESH);
        assert_eq!(f.classify_path(&path(&["meshes", "other.GLB"])), MESH);
        assert!(!f.classify_path(&path(&["shaders", "mesh.wgsl~"])).any());
        assert!(!f.classify_path(&path(&["shaders", ".mesh.wgsl.swp"])).any());
        assert!(!f.classify_path(&path(&["meshes", "slice.gltf.tmp"])).any());
        assert!(
            !f.classify_path(&path(&["meshes", "sub", "slice.gltf"]))
                .any()
        );
        assert!(!f.classify_path(&path(&["shaders"])).any());
    }

    const TEXTURE: Changes = Changes {
        shader: false,
        mesh: false,
        texture: true,
        files: FileSet(0),
        effects: false,
    };

    #[test]
    fn classify_texture_paths() {
        let f = files();
        assert_eq!(
            f.classify_path(&path(&["meshes", "slice_basecolor.png"])),
            TEXTURE
        );
        assert_eq!(f.classify_path(&path(&["meshes", "photo.JPG"])), TEXTURE);
        assert_eq!(f.classify_path(&path(&["meshes", "photo.jpeg"])), TEXTURE);
        assert!(
            !f.classify_path(&path(&["meshes", "slice_basecolor.png.tmp"]))
                .any()
        );
        assert!(!f.classify_path(&path(&["meshes", "sub", "a.png"])).any());
        assert!(!f.classify_path(&path(&["shaders", "a.png"])).any());
        assert!(!f.classify_path(&path(&["a.png"])).any());
    }

    #[test]
    fn texture_events_merge_with_mesh_events() {
        let f = files();
        let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
        let paths = vec![
            path(&["meshes", ".slice_basecolor.png.tmp"]),
            path(&["meshes", "slice_basecolor.png"]),
        ];
        assert_eq!(f.classify_event(&kind, &paths), TEXTURE);
        let remove = EventKind::Remove(RemoveKind::File);
        assert_eq!(
            f.classify_event(&remove, &[path(&["meshes", "slice_basecolor.png"])]),
            TEXTURE
        );
        let open = EventKind::Access(AccessKind::Open(AccessMode::Any));
        assert!(
            !f.classify_event(&open, &[path(&["meshes", "slice_basecolor.png"])])
                .any()
        );
        let mut debouncer = Debouncer::default();
        let t0 = Instant::now();
        debouncer.record(TEXTURE, t0);
        debouncer.record(MESH, t0 + Duration::from_millis(10));
        let ready = debouncer
            .poll(t0 + Duration::from_millis(200))
            .expect("released");
        assert_eq!(
            ready.changes,
            Changes {
                shader: false,
                mesh: true,
                texture: true,
                files: FileSet(0),
                effects: false,
            }
        );
    }

    #[test]
    fn classify_events() {
        let f = files();
        let shader = vec![path(&["shaders", "mesh.wgsl"])];
        let modify = EventKind::Modify(ModifyKind::Any);
        assert_eq!(f.classify_event(&modify, &shader), SHADER);
        let close_write = EventKind::Access(AccessKind::Close(AccessMode::Write));
        assert_eq!(f.classify_event(&close_write, &shader), SHADER);
        let open = EventKind::Access(AccessKind::Open(AccessMode::Any));
        assert!(!f.classify_event(&open, &shader).any());
        let read = EventKind::Access(AccessKind::Read);
        assert!(!f.classify_event(&read, &shader).any());
        let remove = EventKind::Remove(RemoveKind::File);
        assert_eq!(f.classify_event(&remove, &shader), SHADER);
        let create = EventKind::Create(CreateKind::File);
        assert_eq!(f.classify_event(&create, &shader), SHADER);
    }

    #[test]
    fn rename_from_temp_file_counts_for_the_target() {
        let f = files();
        let kind = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
        let paths = vec![
            path(&["shaders", ".mesh.wgsl.tmp"]),
            path(&["shaders", "mesh.wgsl"]),
        ];
        assert_eq!(f.classify_event(&kind, &paths), SHADER);
        let both = vec![
            path(&["meshes", "slice.bin"]),
            path(&["shaders", "mesh.wgsl"]),
        ];
        assert_eq!(
            f.classify_event(&kind, &both),
            Changes {
                shader: true,
                mesh: true,
                texture: false,
                files: FileSet(0),
                effects: false,
            }
        );
    }

    #[test]
    fn classify_the_program_files() {
        let f = files();
        for (index, name) in ["one.json", "two.json"].into_iter().enumerate() {
            let changes = f.classify_path(&path(&["data", name]));
            assert_eq!(changes.files, FileSet::one(index));
            assert!(changes.files.contains(index) && !changes.files.contains(1 - index));
            assert!(changes.any());
            assert!(!changes.shader && !changes.mesh && !changes.texture);
        }
        assert!(!f.classify_path(&path(&["data", "one.json.tmp"])).any());
        assert!(!f.classify_path(&path(&["data", "other.json"])).any());
        assert!(!f.classify_path(&path(&["one.json"])).any());
        assert!(FileSet::one(FileSet::MAX).is_empty());
    }

    #[test]
    fn a_program_without_a_shader_watches_none() {
        let f = WatchedFiles::new(&Path::new("root").join("assets"), &WatchList::default());
        assert!(!f.classify_path(&path(&["shaders", "mesh.wgsl"])).any());
        assert_eq!(f.classify_path(&path(&["meshes", "slice.gltf"])), MESH);
    }

    #[test]
    fn changes_to_both_program_files_are_released_together() {
        let f = files();
        let t0 = Instant::now();
        let mut d = Debouncer::default();
        d.record(f.classify_path(&path(&["data", "one.json"])), t0);
        d.record(f.classify_path(&path(&["data", "two.json"])), t0);
        let ready = d.poll(t0 + DEBOUNCE).expect("ready");
        assert!(ready.changes.files.contains(0) && ready.changes.files.contains(1));
    }

    #[test]
    fn debounce_waits_for_quiet() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut d = Debouncer::default();
        assert_eq!(d.poll(t0), None);
        d.record(SHADER, t0);
        assert_eq!(d.poll(t0 + ms(50)), None);
        d.record(MESH, t0 + ms(100));
        // Quiet period restarts at the last change.
        assert_eq!(d.poll(t0 + ms(150)), None);
        let ready = d.poll(t0 + ms(100) + DEBOUNCE).expect("ready");
        assert_eq!(
            ready.changes,
            Changes {
                shader: true,
                mesh: true,
                texture: false,
                files: FileSet(0),
                effects: false,
            }
        );
        // Latency is measured from the first change, not the last.
        assert_eq!(ready.first_change, t0);
        // Released once; nothing pending afterwards.
        assert_eq!(d.poll(t0 + ms(1000)), None);
    }

    #[test]
    fn slow_polling_releases_on_event_time() {
        // Events stamped on arrival; the main thread only polls once, much later
        // (a slow frame). The batch is released at that first poll.
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut d = Debouncer::default();
        d.record(SHADER, t0);
        d.record(SHADER, t0 + ms(30));
        let ready = d
            .poll(t0 + ms(1400))
            .expect("released at the first slow poll");
        assert_eq!(ready.changes, SHADER);
        assert_eq!(ready.first_change, t0);
    }

    #[test]
    fn irrelevant_changes_do_not_start_a_batch() {
        let t0 = Instant::now();
        let mut d = Debouncer::default();
        d.record(Changes::default(), t0);
        assert_eq!(d.poll(t0 + DEBOUNCE * 2), None);
    }

    #[test]
    fn new_batch_after_release() {
        let t0 = Instant::now();
        let mut d = Debouncer::default();
        d.record(SHADER, t0);
        assert!(d.poll(t0 + DEBOUNCE).is_some());
        let t1 = t0 + DEBOUNCE * 3;
        d.record(MESH, t1);
        let ready = d.poll(t1 + DEBOUNCE).expect("second batch");
        assert_eq!(ready.changes, MESH);
        assert_eq!(ready.first_change, t1);
    }

    #[test]
    fn an_effect_file_and_the_folder_of_them_are_effect_changes() {
        let assets = Path::new("assets");
        let watched = WatchedFiles::new(assets, &WatchList::default());
        for path in ["effects", "effects/a.json"] {
            assert!(watched.classify_path(&assets.join(path)).effects, "{path}");
        }
        for path in [
            "effects/a.json~",
            "effects/.a.swp",
            "a.json",
            "effects/b/a.json",
        ] {
            assert!(!watched.classify_path(&assets.join(path)).any(), "{path}");
        }
    }

    #[test]
    fn a_folder_names_its_files_once_they_are_quiet() {
        let folder = Path::new("root").join("scripts");
        let event = |kind, files: &[&str]| {
            let paths = files.iter().map(|file| folder.join(file));
            paths.fold(Event::new(kind), Event::add_path)
        };
        let modify = EventKind::Modify(ModifyKind::Any);
        let open = EventKind::Access(AccessKind::Open(AccessMode::Any));
        let (t0, ms) = (Instant::now(), Duration::from_millis);
        let mut changes = FolderChanges::default();
        changes.record(&folder, &event(open, &["b"]), t0);
        assert_eq!(changes.take(t0 + DEBOUNCE), None);
        changes.record(&folder, &event(modify, &["b", "parts/a"]), t0);
        changes.record(&folder, &event(modify, &["b"]), t0 + ms(100));
        assert_eq!(changes.take(t0 + DEBOUNCE), None);
        let files = changes.take(t0 + ms(100) + DEBOUNCE);
        let named = [Path::new("b").into(), Path::new("parts").join("a")];
        assert_eq!(files.as_deref(), Some(&named[..]));
        assert_eq!(changes.take(t0 + ms(900)), None);
        // The folder itself, or more events than the system could keep.
        for unknown in [
            Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(folder.clone()),
            Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan),
        ] {
            changes.record(&folder, &event(modify, &["b"]), t0);
            changes.record(&folder, &unknown, t0);
            assert_eq!(changes.take(t0 + DEBOUNCE), Some(Vec::new()));
        }
    }

    /// Waits far longer than it takes, so that a slow computer does not fail.
    fn wait(watcher: &mut FolderWatcher) -> Vec<PathBuf> {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(files) = watcher.poll(Instant::now()) {
                return files;
            }
            assert!(Instant::now() < end, "nothing was told");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Windows may tell so instead of a removal, when it is asked in the middle of one.
    #[test]
    fn a_watch_that_ends_with_an_error_begins_again() {
        let name = format!("arngine-watch-error-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        let mut watcher = FolderWatcher::start(&folder).expect("it starts");
        let (sender, events) = mpsc::channel();
        sender
            .send((Instant::now(), Err(notify::Error::generic("denied"))))
            .expect("it is heard");
        let system = std::mem::replace(&mut watcher.events, events);
        assert_eq!(watcher.poll(Instant::now()), None);
        watcher.events = system;
        assert!(wait(&mut watcher).is_empty());
        while watcher.looks_at.is_some() {
            watcher.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        // What was missed in between is not known either.
        assert!(wait(&mut watcher).is_empty());
        std::fs::write(folder.join("a"), "a").expect("written");
        while !wait(&mut watcher).contains(&PathBuf::from("a")) {}
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn a_folder_whose_watch_ends_with_an_error_is_told_as_gone() {
        let name = format!("arngine-watch-gone-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        let mut watcher = FolderWatcher::start(&folder).expect("it starts");
        // Only the error comes, as when the folder goes in the middle of the system's answer.
        let (sender, events) = mpsc::channel();
        watcher.events = events;
        std::fs::remove_dir_all(&folder).expect("removed");
        let (t0, error) = (Instant::now(), notify::Error::generic("denied"));
        sender.send((t0, Err(error))).expect("it is heard");
        assert_eq!(watcher.poll(t0), None);
        assert_eq!(watcher.poll(t0 + DEBOUNCE), Some(Vec::new()));
        assert_eq!(watcher.poll(t0 + 9 * LOOK_AGAIN), None);
    }

    #[test]
    fn a_folder_that_is_made_later_or_again_is_watched() {
        let name = format!("arngine-watch-{}", std::process::id());
        let above = std::env::temp_dir().join(name);
        let folder = above.join("scripts");
        std::fs::create_dir_all(&above).expect("a folder");
        let mut watcher = FolderWatcher::start(&folder).expect("it starts");
        assert_eq!(watcher.poll(Instant::now()), None);
        for _ in 0..2 {
            std::fs::create_dir_all(folder.join("parts")).expect("a folder");
            assert!(wait(&mut watcher).is_empty());
            let file = Path::new("parts").join("a.luau");
            std::fs::write(folder.join(&file), "a").expect("written");
            while !wait(&mut watcher).contains(&file) {}
            std::fs::remove_dir_all(&folder).expect("removed");
            while !wait(&mut watcher).is_empty() {}
        }
        std::fs::remove_dir_all(&above).expect("removed");
    }
}
