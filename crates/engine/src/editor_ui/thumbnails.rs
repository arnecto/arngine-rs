//! The small pictures of textures and models in the asset browser. One thread makes them,
//! only for the files that a row asks for, from a short queue; the caller's thread turns
//! them into textures and keeps a bounded number. A file with another stamp gets a new one.

mod raster;

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::asset_index::{ASSETS, Entry, Kind, Roots};
use crate::model;
use crate::texture::ImageRgba8;

/// Texels along a side of a picture.
const SIDE: usize = 64;
/// Pictures that are kept: 4 MiB of texels.
const MOST_KEPT: usize = 256;
/// Files that can wait for the thread.
const QUEUE: usize = 16;
/// The largest texture file, and the most texels it may have (64 MiB as RGBA8).
const MAX_PICTURE_BYTES: u64 = 32 << 20;
const MAX_PICTURE_TEXELS: u64 = 1 << 24;
/// The largest model file that is drawn.
const MAX_MODEL_BYTES: u64 = 64 << 20;

struct Job {
    path: String,
    stamp: u64,
    kind: Kind,
    size: u64,
}

struct Made {
    path: String,
    stamp: u64,
    picture: Result<ImageRgba8, String>,
}

/// What there is to show of a file.
#[derive(Default)]
pub(super) enum Picture {
    /// None yet, or none for this kind of file.
    #[default]
    None,
    Ready(TextureHandle),
    /// Why there is none.
    Failed(String),
}

#[derive(Default)]
struct Slot {
    /// The stamp of the file that `picture` shows.
    shown: Option<u64>,
    /// The stamp that the thread has been asked for.
    asked: Option<u64>,
    picture: Picture,
    /// The pass it was last looked at.
    used: u64,
}

#[derive(Default)]
pub(super) struct Thumbnails {
    roots: Roots,
    /// By the path in the index.
    slots: HashMap<String, Slot>,
    jobs: Option<SyncSender<Job>>,
    made: Option<Receiver<Made>>,
    clock: u64,
}

impl fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Thumbnails")
            .field("kept", &self.slots.len())
            .finish_non_exhaustive()
    }
}

impl Thumbnails {
    /// Of the files of `roots`. The thread starts with the first picture asked for.
    pub(super) fn new(roots: Roots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    /// Takes the pictures that the thread has made; does not wait.
    pub(super) fn poll(&mut self, context: &Context) {
        while let Some(Ok(made)) = self.made.as_ref().map(Receiver::try_recv) {
            // Not kept any more: the row has long gone.
            let Some(slot) = self.slots.get_mut(&made.path) else {
                continue;
            };
            slot.shown = Some(made.stamp);
            slot.picture = match made.picture {
                Ok(image) => {
                    let size = [image.width as usize, image.height as usize];
                    let image = ColorImage::from_rgba_unmultiplied(size, &image.pixels);
                    Picture::Ready(context.load_texture(made.path, image, TextureOptions::LINEAR))
                }
                Err(why) => Picture::Failed(why),
            };
        }
    }

    /// The picture of `entry`, for a row in sight: asks for it if the file is new or has
    /// changed. The one of the file as it was is shown until then.
    pub(super) fn of(&mut self, entry: &Entry) -> &Picture {
        const NONE: &Picture = &Picture::None;
        if !matches!(entry.kind, Kind::Texture | Kind::Model) {
            return NONE;
        }
        self.clock += 1;
        if !self.slots.contains_key(&entry.path) {
            if self.slots.len() >= MOST_KEPT {
                self.forget_oldest();
            }
            self.slots.insert(entry.path.clone(), Slot::default());
        }
        let wanted = self
            .slots
            .get(&entry.path)
            .is_some_and(|slot| slot.asked != Some(entry.stamp) && slot.shown != Some(entry.stamp));
        // A full queue is asked again in a later frame.
        let asked = wanted && self.ask(entry);
        match self.slots.get_mut(&entry.path) {
            Some(slot) => {
                if asked {
                    slot.asked = Some(entry.stamp);
                }
                slot.used = self.clock;
                &slot.picture
            }
            None => NONE,
        }
    }

    /// The texture of the file at `below` `assets`, if there is one already.
    pub(super) fn ready(&self, below: &str) -> Option<&TextureHandle> {
        let is_it = |path: &str| {
            let rest = path.strip_prefix(ASSETS);
            rest.and_then(|rest| rest.strip_prefix('/')) == Some(below)
        };
        match &self.slots.iter().find(|(path, _)| is_it(path))?.1.picture {
            Picture::Ready(texture) => Some(texture),
            _ => None,
        }
    }

    fn forget_oldest(&mut self) {
        let oldest = self.slots.iter().min_by_key(|(_, slot)| slot.used);
        if let Some(path) = oldest.map(|(path, _)| path.clone()) {
            self.slots.remove(&path);
        }
    }

    /// Whether the thread took the file of `entry`.
    fn ask(&mut self, entry: &Entry) -> bool {
        if self.jobs.is_none() {
            let (jobs, work) = mpsc::sync_channel(QUEUE);
            let (done, made) = mpsc::channel();
            let roots = self.roots.clone();
            let thread = thread::Builder::new().name("thumbnails".to_string());
            // Without a thread there are no pictures; it is tried again.
            if thread.spawn(move || run(&roots, &work, &done)).is_err() {
                return false;
            }
            self.jobs = Some(jobs);
            self.made = Some(made);
        }
        let job = Job {
            path: entry.path.clone(),
            stamp: entry.stamp,
            kind: entry.kind,
            size: entry.size,
        };
        let sent = self.jobs.as_ref().map(|jobs| jobs.try_send(job));
        !matches!(sent, None | Some(Err(TrySendError::Full(_))))
    }
}

/// The thread: ends when the browser drops its end of the queue.
fn run(roots: &Roots, work: &Receiver<Job>, done: &mpsc::Sender<Made>) {
    for job in work {
        // Looked at again: the file may have gone or become a link since the scan.
        let picture = match roots.resolve(&job.path) {
            Some(file) => panic::catch_unwind(AssertUnwindSafe(|| make(&job, &file)))
                .unwrap_or_else(|_| Err("it cannot be drawn".to_string())),
            None => Err("it is not there".to_string()),
        };
        let made = Made {
            path: job.path,
            stamp: job.stamp,
            picture,
        };
        if done.send(made).is_err() {
            return;
        }
    }
}

fn make(job: &Job, file: &Path) -> Result<ImageRgba8, String> {
    let too_large = || "it is too large for a picture".to_string();
    if job.kind == Kind::Model {
        if job.size > MAX_MODEL_BYTES {
            return Err(too_large());
        }
        let model = model::load(file).map_err(|error| error.to_string())?;
        return raster::draw(&model, SIDE).map_err(str::to_string);
    }
    let mut bytes = Vec::new();
    File::open(file)
        .and_then(|file| file.take(MAX_PICTURE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_PICTURE_BYTES {
        return Err(too_large());
    }
    let image = model::picture(bytes, MAX_PICTURE_TEXELS)?;
    Ok(shrink(&image, SIDE))
}

/// `image` within a `side` x `side` square, in its proportions, clear around it. Each texel
/// is the mean of those under it, weighted by how much they show.
fn shrink(image: &ImageRgba8, side: usize) -> ImageRgba8 {
    let (width, height) = (image.width as usize, image.height as usize);
    let longest = width.max(height).max(1);
    let fitted = |length: usize| (length * side).div_ceil(longest).clamp(1, side);
    let (inner_width, inner_height) = (fitted(width), fitted(height));
    let (left, top) = ((side - inner_width) / 2, (side - inner_height) / 2);
    let mut pixels = vec![0; side * side * 4];
    // The texels of the source under one of the picture; at least one.
    let under = |at: usize, of: usize, length: usize| {
        let from = (at * length / of).min(length.saturating_sub(1));
        from..((at + 1) * length / of).max(from + 1).min(length)
    };
    for y in 0..inner_height {
        for x in 0..inner_width {
            let mut sum = [0_u64; 4];
            let mut count = 0;
            for row in under(y, inner_height, height) {
                for column in under(x, inner_width, width) {
                    let from = (row * width + column) * 4;
                    let Some(texel) = image.pixels.get(from..from + 4) else {
                        continue;
                    };
                    let alpha = u64::from(texel[3]);
                    for (sum, &value) in sum.iter_mut().zip(&texel[..3]) {
                        *sum += u64::from(value) * alpha;
                    }
                    sum[3] += alpha;
                    count += 1;
                }
            }
            let to = ((top + y) * side + left + x) * 4;
            for (place, value) in pixels[to..to + 3].iter_mut().zip(sum) {
                *place = value.checked_div(sum[3]).unwrap_or(0) as u8;
            }
            pixels[to + 3] = sum[3].checked_div(count).unwrap_or(0) as u8;
        }
    }
    ImageRgba8 {
        width: side as u32,
        height: side as u32,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::asset_index::AssetIndex;
    use crate::asset_index::tests::Temp;

    /// The PNG texture that ships with the engine.
    fn png() -> Vec<u8> {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/meshes/slice_basecolor.png"),
        )
        .expect("the shipped texture")
    }

    /// Asks for the picture of `entry` until there is one of its stamp.
    fn wait(thumbnails: &mut Thumbnails, context: &Context, entry: &Entry) -> bool {
        let start = Instant::now();
        loop {
            thumbnails.poll(context);
            thumbnails.of(entry);
            let slot = &thumbnails.slots[&entry.path];
            if slot.shown == Some(entry.stamp) {
                return matches!(slot.picture, Picture::Ready(_));
            }
            assert!(start.elapsed() < Duration::from_secs(60), "no picture");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn entry_of(index: &AssetIndex, path: &str) -> Entry {
        let found = index.entries().iter().find(|entry| entry.path == path);
        found.expect("listed").clone()
    }

    #[test]
    fn pictures_are_made_marked_when_broken_and_made_again_for_a_changed_file() {
        let temp = Temp::new("thumbnails");
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/crate.glb");
        temp.write(
            "assets/crate.glb",
            &std::fs::read(shipped).expect("the crate"),
        );
        temp.write("assets/t.png", &png());
        temp.write("assets/bad.png", b"\x89PNG\r\n\x1a\nnothing");
        temp.write("assets/bad.glb", b"glTF");
        // 100,000 x 100,000 by its header: refused before anything is decoded.
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        huge.extend([0, 1, 0x86, 0xA0, 0, 1, 0x86, 0xA0, 8, 6, 0, 0, 0]);
        temp.write("assets/huge.png", &huge);
        let mut index = AssetIndex::scanned(temp.roots());
        let context = Context::default();
        let mut thumbnails = Thumbnails::new(temp.roots());
        for good in ["assets/crate.glb", "assets/t.png"] {
            assert!(
                wait(&mut thumbnails, &context, &entry_of(&index, good)),
                "{good}"
            );
        }
        assert!(thumbnails.ready("crate.glb").is_some());
        for bad in ["assets/bad.png", "assets/bad.glb", "assets/huge.png"] {
            assert!(
                !wait(&mut thumbnails, &context, &entry_of(&index, bad)),
                "{bad}"
            );
        }

        temp.write("assets/bad.png", &png());
        index.rescan();
        assert!(wait(
            &mut thumbnails,
            &context,
            &entry_of(&index, "assets/bad.png")
        ));
    }

    #[test]
    fn the_cache_and_the_queue_are_bounded_and_only_what_is_asked_for_is_made() {
        let mut thumbnails = Thumbnails::default();
        let entry = |n: usize| Entry {
            path: format!("assets/{n}.png"),
            kind: Kind::Texture,
            size: 1,
            stamp: 1,
        };
        for n in 0..MOST_KEPT + 20 {
            thumbnails.of(&entry(n));
        }
        assert_eq!(thumbnails.slots.len(), MOST_KEPT);
        assert!(!thumbnails.slots.contains_key("assets/0.png"));
        // A sound has none and takes no room.
        let sound = Entry {
            kind: Kind::Sound,
            ..entry(9999)
        };
        assert!(matches!(thumbnails.of(&sound), Picture::None));
        assert_eq!(thumbnails.slots.len(), MOST_KEPT);
    }

    #[test]
    fn a_picture_keeps_its_proportions_and_a_model_is_drawn_in_the_middle() {
        let wide = ImageRgba8 {
            width: 8,
            height: 4,
            pixels: [200, 10, 10, 255].repeat(32),
        };
        let small = shrink(&wide, 4);
        let alpha: Vec<u8> = small.pixels.chunks(4).map(|texel| texel[3]).collect();
        assert_eq!(
            alpha,
            [
                0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0
            ]
        );
        assert_eq!(&small.pixels[16..20], [200, 10, 10, 255]);

        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/crate.glb");
        let crate_model = model::load(&shipped).expect("loads");
        let picture = raster::draw(&crate_model, 32).expect("draws");
        let alpha = |x: usize, y: usize| picture.pixels[(y * 32 + x) * 4 + 3];
        assert_eq!(alpha(16, 16), 255);
        assert_eq!(alpha(0, 0), 0);
    }
}
