//! The two threads of the index. One watches the folders and scans them after a change; the
//! other loads the models that are new or changed, one at a time.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::{Entry, Facts, Kind, Roots, Update, scan};
use crate::hot_reload::DEBOUNCE;
use crate::log;
use crate::model;

/// Files that keep changing are still listed this often.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

pub(super) enum Signal {
    Event(notify::Result<Event>),
    Stop,
}

/// A model to load.
struct Job {
    path: String,
    stamp: u64,
}

/// Ends the threads when it is dropped.
pub(super) struct Handle(Sender<Signal>);

impl Drop for Handle {
    fn drop(&mut self) {
        // The thread may be gone already.
        let _ = self.0.send(Signal::Stop);
    }
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Handle")
    }
}

pub(super) fn start(roots: Roots, updates: Sender<Update>) -> Result<Handle, std::io::Error> {
    let (signals, received) = mpsc::channel();
    let (jobs, work) = mpsc::channel();
    let models = (roots.clone(), updates.clone());
    thread::Builder::new()
        .name("asset models".to_string())
        .spawn(move || load_models(&models.0, &work, &models.1))?;
    let events = signals.clone();
    thread::Builder::new()
        .name("asset index".to_string())
        .spawn(move || run(&roots, events, &received, &updates, &jobs))?;
    Ok(Handle(signals))
}

fn load_models(roots: &Roots, work: &Receiver<Job>, updates: &Sender<Update>) {
    // What was last logged for a path, so that a broken model is said once.
    let mut broken: HashMap<String, String> = HashMap::new();
    for Job { path, stamp } in work {
        // Looked at again: the file may have become a link since the scan.
        let Some(file) = roots.resolve(&path) else {
            continue;
        };
        let state = model::load(&file)
            .map(Facts::of)
            .map_err(|error| error.to_string());
        match &state {
            Ok(_) => {
                broken.remove(&path);
            }
            Err(error) => {
                if broken.get(&path) != Some(error) {
                    log::error("assets", format_args!("{path}: {error}"));
                    broken.insert(path.clone(), error.clone());
                }
            }
        }
        if updates.send(Update::Model { path, stamp, state }).is_err() {
            return;
        }
    }
}

/// Whether a change event can change the list. Reading a file, which the other thread does,
/// is none.
fn relevant(roots: &Roots, event: &Event) -> bool {
    let changes = match event.kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        _ => true,
    };
    let inside = |path: &Path| roots.named().any(|(_, root)| path.starts_with(root));
    event.need_rescan()
        || changes && (event.paths.is_empty() || event.paths.iter().any(|path| inside(path)))
}

/// Which of the folders are watched, and the folders above them, which tell when one is made
/// or removed.
struct Watched {
    watcher: RecommendedWatcher,
    folders: HashSet<&'static str>,
}

impl Watched {
    fn attach(&mut self, roots: &Roots) {
        for (name, root) in roots.named() {
            if !self.folders.contains(name) && root.is_dir() {
                match self.watcher.watch(root, RecursiveMode::Recursive) {
                    Ok(()) => {
                        self.folders.insert(name);
                    }
                    Err(error) => log::error(
                        "assets",
                        format_args!("cannot watch {}: {error}", root.display()),
                    ),
                }
            }
        }
    }

    /// Forgets the watch of a folder that was itself made, removed or renamed.
    fn forget_replaced(&mut self, roots: &Roots, event: &Event) {
        if !matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        ) {
            return;
        }
        for (name, root) in roots.named() {
            if event.paths.iter().any(|path| path == root) && self.folders.remove(name) {
                // It fails if the folder is gone, which is as good.
                let _ = self.watcher.unwatch(root);
            }
        }
    }
}

fn watcher(roots: &Roots, signals: Sender<Signal>) -> notify::Result<Watched> {
    let mut watcher = notify::recommended_watcher(move |event| {
        // Fails only while shutting down.
        let _ = signals.send(Signal::Event(event));
    })?;
    let mut above = HashSet::new();
    for (_, root) in roots.named() {
        if let Some(parent) = root.parent()
            && parent.is_dir()
            && above.insert(parent)
        {
            watcher.watch(parent, RecursiveMode::NonRecursive)?;
        }
    }
    Ok(Watched {
        watcher,
        folders: HashSet::new(),
    })
}

fn run(
    roots: &Roots,
    signals: Sender<Signal>,
    received: &Receiver<Signal>,
    updates: &Sender<Update>,
    jobs: &Sender<Job>,
) {
    // Watching starts before the first scan, so that no change falls between them.
    let mut watched = match watcher(roots, signals) {
        Ok(watched) => Some(watched),
        Err(error) => {
            log::error(
                "assets",
                format_args!("cannot watch the files, the list will not follow them: {error}"),
            );
            None
        }
    };
    let mut scheduler = Scheduler::default();
    let mut sent: Option<Vec<Entry>> = None;
    let mut told: Vec<String> = Vec::new();
    loop {
        if let Some(watched) = &mut watched {
            watched.attach(roots);
        }
        let found = scan(roots);
        for problem in found.problems.iter().filter(|p| !told.contains(p)) {
            log::warning("assets", problem);
        }
        told = found.problems;
        if sent.as_ref() != Some(&found.entries) {
            let work = scheduler.jobs(&found.entries);
            if updates.send(Update::Files(found.entries.clone())).is_err() {
                return;
            }
            for job in work {
                if jobs.send(job).is_err() {
                    return;
                }
            }
            sent = Some(found.entries);
        }
        // Wait for a change, then for the changes to settle.
        let mut since: Option<Instant> = None;
        loop {
            let signal = match since {
                None => received.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(since) if since.elapsed() >= LONGEST_WAIT => break,
                Some(_) => received.recv_timeout(DEBOUNCE),
            };
            match signal {
                Ok(Signal::Event(Ok(event))) => {
                    if relevant(roots, &event) {
                        if let Some(watched) = &mut watched {
                            watched.forget_replaced(roots, &event);
                        }
                        since.get_or_insert_with(Instant::now);
                    }
                }
                Ok(Signal::Event(Err(error))) => {
                    log::error("assets", format_args!("file list watcher: {error}"));
                }
                Err(RecvTimeoutError::Timeout) => break,
                Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Which models have been asked for, so that each version of a file is loaded once.
#[derive(Default)]
struct Scheduler {
    asked: HashMap<String, u64>,
}

impl Scheduler {
    /// The models of `entries` that are new or changed.
    fn jobs(&mut self, entries: &[Entry]) -> Vec<Job> {
        let mut now = HashMap::new();
        let mut jobs = Vec::new();
        for entry in entries.iter().filter(|e| e.kind == Kind::Model) {
            if self.asked.get(&entry.path) != Some(&entry.stamp) {
                jobs.push(Job {
                    path: entry.path.clone(),
                    stamp: entry.stamp,
                });
            }
            now.insert(entry.path.clone(), entry.stamp);
        }
        self.asked = now;
        jobs
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::AssetIndex;
    use super::super::tests::Temp;
    use super::*;

    #[test]
    fn each_version_of_a_model_is_asked_for_once() {
        let temp = Temp::new("jobs");
        temp.write("assets/a.glb", b"1");
        temp.write("assets/s.wav", b"1");
        let mut scheduler = Scheduler::default();
        let entries = scan(&temp.roots()).entries;
        assert_eq!(scheduler.jobs(&entries).len(), 1);
        assert_eq!(scheduler.jobs(&entries).len(), 0);
        temp.write("assets/a.glb", b"12");
        assert_eq!(scheduler.jobs(&scan(&temp.roots()).entries).len(), 1);
        assert_eq!(scheduler.jobs(&[]).len(), 0);
        assert_eq!(scheduler.jobs(&scan(&temp.roots()).entries).len(), 1);
    }

    /// Waits until `done`, far longer than it takes, so that a slow machine does not fail.
    fn wait(index: &mut AssetIndex, what: &str, done: impl Fn(&AssetIndex) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(index) {
            assert!(Instant::now() < end, "{what}: {:?}", index.entries());
            thread::sleep(Duration::from_millis(20));
            index.poll();
        }
    }

    #[test]
    fn the_threads_list_new_files_and_mark_a_broken_model() {
        let temp = Temp::new("threads");
        // The folder of the scenes is made later, as by the first Save.
        fs::remove_dir(temp.0.join("scenes")).expect("removes");
        temp.write("assets/broken.glb", b"not a model");
        let mut index = AssetIndex::new(temp.roots());
        index.start();
        wait(&mut index, "the broken model", |index| {
            let entry = index.entries().first();
            entry.is_some_and(|e| index.model(e).is_some_and(Result::is_err))
        });
        temp.write("scenes/yard.json", b"{}");
        wait(&mut index, "the new scene", |index| {
            index.entries().iter().any(|e| e.path == "scenes/yard.json")
        });
    }
}
