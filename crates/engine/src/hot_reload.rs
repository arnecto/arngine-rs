//! Asset hot reload (slice spec section 3.6): file watching, change classification
//! and debouncing.
//!
//! `notify` delivers events on its own thread; they are stamped with their arrival
//! time there, travel through an `mpsc` channel and are drained on the main thread,
//! where all GPU work happens. Stamping on arrival keeps the debounce correct when the
//! main thread polls rarely (slow frames): the quiet period is measured between real
//! events, not between polls. The classification
//! and debounce logic below has no file-system or GPU dependency, so it is unit tested.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::car_type::CarType;

/// Quiet period after the last change event before a reload runs. Editors often emit
/// several events per save (truncate, write, rename); they are merged into one reload.
pub const DEBOUNCE: Duration = Duration::from_millis(120);

/// Which assets a set of events touched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub shader: bool,
    pub mesh: bool,
    /// An image file next to the meshes (a texture the glTF references).
    pub texture: bool,
    /// The car data file of each type, by `CarType::index`.
    pub cars: [bool; CarType::ALL.len()],
}

impl Changes {
    pub fn any(self) -> bool {
        self.shader || self.mesh || self.texture || self.cars.contains(&true)
    }

    fn merge(&mut self, other: Changes) {
        self.shader |= other.shader;
        self.mesh |= other.mesh;
        self.texture |= other.texture;
        for (car, other) in self.cars.iter_mut().zip(other.cars) {
            *car |= other;
        }
    }
}

/// The files that matter for hot reload, derived from the assets directory.
#[derive(Clone, Debug)]
pub struct WatchedFiles {
    shader_file: PathBuf,
    meshes_dir: PathBuf,
    car_files: [PathBuf; CarType::ALL.len()],
}

impl WatchedFiles {
    /// The files of a scene that uses the shader `shader_name`; the data files of all car
    /// types count, whatever is driven.
    pub fn new(assets_dir: &Path, shader_name: &str) -> Self {
        Self {
            shader_file: assets_dir.join("shaders").join(shader_name),
            meshes_dir: assets_dir.join("meshes"),
            car_files: CarType::ALL.map(|car_type| assets_dir.join(car_type.data_file())),
        }
    }

    /// Classifies one changed path. The shader is the exact shader file; the mesh is
    /// any glTF, binary buffer or GLB file directly in the meshes directory (a mesh
    /// edit may touch the `.gltf`, its `.bin`, or both). A texture is any PNG or JPEG
    /// file directly in the meshes directory (the images a glTF there references).
    /// The car data is exactly the data file of each car type. Other files, such as
    /// editor temporary files, are ignored.
    pub fn classify_path(&self, path: &Path) -> Changes {
        let shader = path == self.shader_file;
        let in_meshes_dir = path.parent() == Some(self.meshes_dir.as_path());
        let has_extension = |names: &[&str]| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| names.iter().any(|name| ext.eq_ignore_ascii_case(name)))
        };
        let mesh = in_meshes_dir && has_extension(&["gltf", "bin", "glb"]);
        let texture = in_meshes_dir && has_extension(&["png", "jpg", "jpeg"]);
        Changes {
            shader,
            mesh,
            texture,
            cars: std::array::from_fn(|i| path == self.car_files[i]),
        }
    }

    /// Classifies a whole event. Plain access events (open, read) are ignored, because
    /// reloading reads the files and would otherwise trigger itself; a close after
    /// writing counts as a change.
    pub fn classify_event(&self, kind: &EventKind, paths: &[PathBuf]) -> Changes {
        let relevant = match kind {
            EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
            EventKind::Access(_) => false,
            _ => true,
        };
        let mut changes = Changes::default();
        if relevant {
            for path in paths {
                changes.merge(self.classify_path(path));
            }
        }
        changes
    }
}

/// Collects changes and releases them once no new change arrived for `DEBOUNCE`.
#[derive(Debug, Default)]
pub struct Debouncer {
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
    pub fn record(&mut self, changes: Changes, now: Instant) {
        if !changes.any() {
            return;
        }
        self.pending.merge(changes);
        self.first_change.get_or_insert(now);
        self.last_change = Some(now);
    }

    /// Returns the pending batch once `DEBOUNCE` has passed since the last change
    /// (`now` is the poll time), and resets. Returns `None` while changes are still arriving or nothing is pending.
    pub fn poll(&mut self, now: Instant) -> Option<ReadyChanges> {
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
pub struct AssetWatcher {
    // Kept alive for as long as events are wanted; dropping it stops watching.
    _watcher: RecommendedWatcher,
    events: Receiver<(Instant, notify::Result<Event>)>,
    files: WatchedFiles,
    debouncer: Debouncer,
    disconnected: bool,
}

impl AssetWatcher {
    /// Starts a recursive watch on `assets_dir`. `shader_name` is the file in its
    /// `shaders` directory that the running scene uses.
    pub fn start(assets_dir: &Path, shader_name: &str) -> Result<Self, String> {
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
            files: WatchedFiles::new(assets_dir, shader_name),
            debouncer: Debouncer::default(),
            disconnected: false,
        })
    }

    /// Drains all queued events without blocking and returns a batch when it is ready
    /// to reload. Watcher errors are logged and otherwise ignored.
    pub fn poll(&mut self, now: Instant) -> Option<ReadyChanges> {
        while !self.disconnected {
            match self.events.try_recv() {
                Ok((at, Ok(event))) => {
                    let changes = self.files.classify_event(&event.kind, &event.paths);
                    self.debouncer.record(changes, at);
                }
                Ok((_, Err(err))) => eprintln!("error: asset watcher: {err}"),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    eprintln!("error: asset watcher stopped; hot reload is off");
                    self.disconnected = true;
                }
            }
        }
        self.debouncer.poll(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};

    fn files() -> WatchedFiles {
        WatchedFiles::new(&Path::new("root").join("assets"), "mesh.wgsl")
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
        cars: [false; 2],
    };
    const MESH: Changes = Changes {
        shader: false,
        mesh: true,
        texture: false,
        cars: [false; 2],
    };

    #[test]
    fn classify_paths() {
        let f = files();
        assert_eq!(f.classify_path(&path(&["shaders", "mesh.wgsl"])), SHADER);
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
        cars: [false; 2],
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
                cars: [false; 2]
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
                cars: [false; 2]
            }
        );
    }

    #[test]
    fn classify_the_car_files() {
        let f = files();
        for car_type in CarType::ALL {
            let name = format!("{}.json", car_type.name());
            let changes = f.classify_path(&path(&["cars", &name]));
            assert_eq!(changes.cars, CarType::ALL.map(|t| t == car_type));
            assert!(changes.any());
            assert!(!changes.shader && !changes.mesh && !changes.texture);
        }
        assert!(!f.classify_path(&path(&["cars", "sedan.json.tmp"])).any());
        assert!(!f.classify_path(&path(&["cars", "other.json"])).any());
    }

    #[test]
    fn changes_to_both_car_files_are_released_together() {
        let f = files();
        let t0 = Instant::now();
        let mut d = Debouncer::default();
        d.record(f.classify_path(&path(&["cars", "sedan.json"])), t0);
        d.record(f.classify_path(&path(&["cars", "crossover.json"])), t0);
        let ready = d.poll(t0 + DEBOUNCE).expect("ready");
        assert_eq!(ready.changes.cars, [true; 2]);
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
                cars: [false; 2]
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
}
