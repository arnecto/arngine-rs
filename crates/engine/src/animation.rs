//! The clips that characters play (`docs/PLAN_ANIMATION.md`, 3.4): a layer for the whole body,
//! one that replaces it from a bone on, and one that adds to both, each with fades. A layer
//! plays one clip, or two loops mixed by a weight. Which clip plays, where it is and how far a
//! fade has come is part of the simulation: it moves in the fixed step and is in the hash. The
//! pose is worked out of it when someone asks, a game (`Tick::bone_pose`) or the renderer, by
//! the same way for both. No GPU types.

use std::cell::Cell;

use glam::Quat;

use crate::game::AnimationLayer;
use crate::hash::Fnv1a64;
use crate::rig::{Parts, Placed, Rig};
use crate::world::ObjectId;

/// A step in seconds. The times are kept with 64 bits: 32 would drift from the steps within
/// a clip of some minutes.
const STEP: f64 = 1.0 / 60.0;
/// A time this near to the end is the end, in seconds: the steps do not add up exactly, and
/// 180 of them are to be 3 s. Far less than a step.
const NEAR: f64 = 1.0e-4;
/// The fastest that a clip plays, forwards and backwards.
pub(crate) const MOST_SPEED: f32 = 4.0;

/// The second of two loops that are mixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mix {
    clip: usize,
    /// In seconds.
    length: f64,
    /// From 0, the first loop alone, to 1, this one alone.
    weight: f32,
}

impl Mix {
    /// `clip` is a number of the rig, `length` that of the clip and `weight` from 0 to 1.
    pub(crate) fn new((clip, length): (usize, f32), weight: f32) -> Self {
        Self {
            clip,
            length: f64::from(length),
            weight,
        }
    }
}

/// What a layer plays: one clip, or two loops in step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Playing {
    /// See `Rig::clip`.
    clip: usize,
    /// In seconds.
    length: f64,
    time: f64,
    /// It is always at the same share of its round as `clip`.
    mix: Option<Mix>,
    /// How much of it the added layer adds; 1 in the others.
    weight: f32,
    speed: f32,
    looped: bool,
    /// Seconds in which the upper layer lets go of the body after the clip.
    fade: f32,
    /// The bone from which on the upper or the added layer moves the body.
    first: usize,
    /// It has come to its end and stays there.
    over: bool,
}

impl Playing {
    /// At its beginning. `clip` and `first` are numbers of the rig, `length` is that of the
    /// clip, and `speed` is within `MOST_SPEED`.
    pub(crate) fn new(
        (clip, length): (usize, f32),
        looped: bool,
        speed: f32,
        fade: f32,
        first: usize,
    ) -> Self {
        let length = f64::from(length);
        Self {
            clip,
            length,
            time: if speed < 0.0 && !looped { length } else { 0.0 },
            mix: None,
            weight: 1.0,
            speed,
            looped,
            fade,
            first,
            over: false,
        }
    }

    /// The same mixed with a second loop.
    pub(crate) fn mixed(self, mix: Option<Mix>) -> Self {
        Self { mix, ..self }
    }

    /// The same with a weight from 0 to 1, for the added layer.
    pub(crate) fn weighed(self, weight: f32) -> Self {
        Self { weight, ..self }
    }

    /// Whether `other` would only go on with it.
    fn is_same_loop(&self, other: &Self) -> bool {
        let clips = |playing: &Self| (playing.clip, playing.mix.map(|mix| mix.clip), playing.first);
        self.looped && other.looped && clips(self) == clips(other)
    }

    /// Takes over what may change in a loop that goes on.
    fn follow(&mut self, next: &Self) {
        (self.speed, self.weight, self.mix) = (next.speed, next.weight, next.mix);
    }

    /// Rounds that the mix makes while `clip` alone makes one, both at the same speed.
    fn rate(&self) -> f64 {
        match &self.mix {
            Some(mix) if mix.length > 0.0 => {
                let second = self.length / mix.length;
                1.0 + (second - 1.0) * f64::from(mix.weight)
            }
            _ => 1.0,
        }
    }

    /// Where a bone is; `of` says it for a clip and the time in it. Asks for no clip that has
    /// no part in it.
    fn sample(&self, of: impl Fn(usize, f32) -> Parts) -> Parts {
        let first = || of(self.clip, self.seconds());
        let Some(mix) = self.mix.filter(|mix| mix.weight > 0.0) else {
            return first();
        };
        let time = if self.length > 0.0 {
            self.time / self.length * mix.length
        } else {
            0.0
        };
        let second = of(mix.clip, time as f32);
        if mix.weight < 1.0 {
            first().mixed(second, mix.weight)
        } else {
            second
        }
    }

    fn at(&self, rig: &Rig, bone: usize) -> Parts {
        self.sample(|clip, time| rig.at(bone, clip, time))
    }

    /// `at` with the turn in the frame of the model, all bones above moved by it, too.
    fn turned_at(&self, rig: &Rig, bone: usize) -> Parts {
        self.sample(|clip, time| Parts {
            rotation: rig.turn_at(bone, clip, time).normalize(),
            ..rig.at(bone, clip, time)
        })
    }

    /// What it adds to a bone: how far the clip has moved it since its first frame.
    fn added(&self, rig: &Rig, bone: usize) -> Parts {
        if self.weight == 0.0 {
            return Parts::NOTHING;
        }
        let since = self.at(rig, bone).since(rig.at(bone, self.clip, 0.0));
        Parts::NOTHING.mixed(since, self.weight)
    }

    /// One step. Whether it came to its end in it.
    fn step(&mut self) -> bool {
        if self.over {
            return false;
        }
        self.time += STEP * f64::from(self.speed) * self.rate();
        if self.looped {
            self.time = if self.length > 0.0 {
                self.time.rem_euclid(self.length)
            } else {
                0.0
            };
            return false;
        }
        if self.speed > 0.0 && self.time >= self.length - NEAR {
            (self.time, self.over) = (self.length, true);
        } else if self.speed < 0.0 && self.time <= NEAR {
            (self.time, self.over) = (0.0, true);
        }
        self.over
    }

    fn seconds(&self) -> f32 {
        self.time as f32
    }

    fn hash(&self, hasher: &mut Fnv1a64) {
        hasher.write(&(self.clip as u64).to_le_bytes());
        hasher.write(&(self.first as u64).to_le_bytes());
        hasher.write(&self.time.to_bits().to_le_bytes());
        hasher.write(&self.speed.to_bits().to_le_bytes());
        hasher.write(&self.fade.to_bits().to_le_bytes());
        hasher.write(&self.weight.to_bits().to_le_bytes());
        hasher.write(&[self.looped, self.over, self.mix.is_some()].map(u8::from));
        if let Some(mix) = &self.mix {
            hasher.write(&(mix.clip as u64).to_le_bytes());
            hasher.write(&mix.weight.to_bits().to_le_bytes());
        }
    }
}

/// How far a layer has come from the pose in which its last change found it.
#[derive(Clone, Copy, Debug)]
struct Fade {
    time: f64,
    length: f64,
}

impl Fade {
    /// One step. Whether it goes on.
    fn step(&mut self) -> bool {
        self.time += STEP;
        self.time < self.length - NEAR
    }

    fn share(&self) -> f32 {
        (self.time / self.length) as f32
    }
}

/// A layer goes from the pose `start` to that of `playing`. Without the one or the other it
/// comes from or goes to what is below it: the lower layer for the upper one, for the lower
/// one the bones as the file has them, and nothing for the added one.
#[derive(Default)]
struct Layer {
    playing: Option<Playing>,
    fade: Option<Fade>,
    /// One for each bone, `None` for those that the layer did not move. The turn is relative
    /// to the parent, but that of a bone whose parent the layer did not move is in the frame
    /// of the model. In the added layer it is what it added. It means something only while
    /// there is a fade.
    start: Vec<Option<Parts>>,
}

impl Layer {
    fn is_idle(&self) -> bool {
        self.playing.is_none() && self.fade.is_none()
    }

    /// Fades to `next` in `fade` seconds from `held`, which gets the room of the old `start`.
    fn change(&mut self, next: Option<Playing>, fade: f32, held: &mut Vec<Option<Parts>>) {
        self.playing = next;
        std::mem::swap(&mut self.start, held);
        self.fade = (fade > 0.0).then_some(Fade {
            time: 0.0,
            length: f64::from(fade),
        });
    }

    /// One step. Whether its clip came to its end in it.
    fn step(&mut self) -> bool {
        if self.fade.as_mut().is_some_and(|fade| !fade.step()) {
            self.fade = None;
        }
        self.playing.as_mut().is_some_and(Playing::step)
    }

    fn held(&self, bone: usize) -> Option<Parts> {
        *self.start.get(bone)?
    }

    /// Where it has the bone as the lower layer.
    fn whole(&self, rig: &Rig, bone: usize) -> Parts {
        let rest = || rig.rest(bone);
        let playing = self.playing.as_ref();
        let end = playing.map_or_else(rest, |playing| playing.at(rig, bone));
        match &self.fade {
            Some(fade) => self
                .held(bone)
                .unwrap_or_else(rest)
                .mixed(end, fade.share()),
            None => end,
        }
    }

    /// What it adds to the bone as the added layer.
    fn more(&self, rig: &Rig, bone: usize) -> Parts {
        let playing = self.playing.as_ref();
        let clip = playing.filter(|playing| rig.is_under(bone, playing.first));
        let end = clip.map_or(Parts::NOTHING, |playing| playing.added(rig, bone));
        match &self.fade {
            Some(fade) => self
                .held(bone)
                .unwrap_or(Parts::NOTHING)
                .mixed(end, fade.share()),
            None => end,
        }
    }

    /// Whether it moves the bone as the upper layer.
    fn takes(&self, rig: &Rig, bone: usize) -> bool {
        let clip = self.playing.as_ref();
        clip.is_some_and(|playing| rig.is_under(bone, playing.first))
            || self.fade.is_some() && self.held(bone).is_some()
    }

    /// Where it has the bone as the upper layer, over what `lower` says. `parent` is how the
    /// parent of the bone is turned in the frame of the model.
    fn over(&self, rig: &Rig, bone: usize, parent: Quat, lower: impl Fn() -> Parts) -> Parts {
        let playing = self.playing.as_ref();
        let clip = playing.filter(|playing| rig.is_under(bone, playing.first));
        let end = clip.map(|playing| {
            if bone != playing.first {
                return playing.at(rig, bone);
            }
            let mut parts = playing.turned_at(rig, bone);
            parts.rotation = parent.conjugate() * parts.rotation;
            parts
        });
        let Some(fade) = &self.fade else {
            return end.unwrap_or_else(lower);
        };
        let start = self.held(bone).map(|mut parts| {
            let above = rig.parent(bone).and_then(|above| self.held(above));
            if above.is_none() {
                parts.rotation = parent.conjugate() * parts.rotation;
            }
            parts
        });
        if start.is_none() && end.is_none() {
            return lower();
        }
        let start = start.unwrap_or_else(&lower);
        start.mixed(end.unwrap_or_else(&lower), fade.share())
    }

    fn hash(&self, hasher: &mut Fnv1a64) {
        let parts = [self.playing.is_some(), self.fade.is_some()];
        hasher.write(&parts.map(u8::from));
        if let Some(playing) = &self.playing {
            playing.hash(hasher);
        }
        let Some(fade) = &self.fade else {
            return;
        };
        for seconds in [fade.time, fade.length] {
            hasher.write(&seconds.to_bits().to_le_bytes());
        }
        for held in &self.start {
            hasher.write(&[u8::from(held.is_some())]);
            let Some(held) = held else {
                continue;
            };
            let places = [held.scale, held.translation].map(|v| v.to_array());
            let values = places.into_iter().flatten();
            for value in values.chain(held.rotation.to_array()) {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
    }
}

/// What a character plays.
#[derive(Default)]
pub(crate) struct Animated {
    lower: Layer,
    upper: Layer,
    added: Layer,
}

/// Room to work in, kept to be used again.
#[derive(Default)]
struct Room {
    placed: Vec<Placed>,
    held: Vec<Option<Parts>>,
}

impl Animated {
    fn layer(&mut self, layer: AnimationLayer) -> &mut Layer {
        match layer {
            AnimationLayer::Lower => &mut self.lower,
            AnimationLayer::Upper => &mut self.upper,
            AnimationLayer::Added => &mut self.added,
        }
    }

    fn is_idle(&self) -> bool {
        self.lower.is_idle() && self.upper.is_idle() && self.added.is_idle()
    }

    /// Where a bone is relative to its parent, which is turned by `parent` in the frame of
    /// the model.
    fn local(&self, rig: &Rig, bone: usize, parent: Quat) -> Parts {
        let below = self.below(rig, bone, parent);
        if self.added.is_idle() {
            return below;
        }
        below.then(self.added.more(rig, bone))
    }

    /// `local` without what the added layer adds.
    fn below(&self, rig: &Rig, bone: usize, parent: Quat) -> Parts {
        let lower = || self.lower.whole(rig, bone);
        self.upper.over(rig, bone, parent, lower)
    }

    /// Lets a layer go over to `next` from the pose of now.
    fn change(
        &mut self,
        rig: &Rig,
        layer: AnimationLayer,
        next: Option<Playing>,
        fade: f32,
        room: &mut Room,
    ) {
        let Room { placed, held } = room;
        held.clear();
        if fade > 0.0 {
            match layer {
                AnimationLayer::Lower => {
                    let bones = 0..rig.bones();
                    held.extend(bones.map(|bone| Some(self.lower.whole(rig, bone))));
                }
                AnimationLayer::Upper => {
                    place(Some(self), rig, rig.bones(), placed);
                    for bone in 0..rig.bones() {
                        let above = rig.parent(bone);
                        let parts = self.upper.takes(rig, bone).then(|| {
                            let turn = above.map_or(Quat::IDENTITY, |above| placed[above].turn);
                            let mut parts = self.below(rig, bone, turn);
                            if above.is_none_or(|above| held[above].is_none()) {
                                parts.rotation = (turn * parts.rotation).normalize();
                            }
                            parts
                        });
                        held.push(parts);
                    }
                }
                AnimationLayer::Added => {
                    let bones = 0..rig.bones();
                    held.extend(bones.map(|bone| Some(self.added.more(rig, bone))));
                }
            }
        }
        self.layer(layer).change(next, fade, held);
    }
}

/// Fills `placed` with the first `count` bones of a character as it is now: as its file has
/// it if it plays nothing.
pub(crate) fn place(
    animated: Option<&Animated>,
    rig: &Rig,
    count: usize,
    placed: &mut Vec<Placed>,
) {
    rig.place(count, placed, |bone, parent| {
        animated.map(|animated| animated.local(rig, bone, parent))
    });
}

/// What the characters of a level play.
#[derive(Default)]
pub(crate) struct Animations {
    /// Those that play something, in the order of their ids.
    all: Vec<(ObjectId, Animated)>,
    /// The clips that came to their end in the last step.
    done: Vec<(ObjectId, AnimationLayer)>,
    /// In a cell because a question of a game needs it, too.
    room: Cell<Room>,
}

impl Animations {
    pub(crate) fn clear(&mut self) {
        self.all.clear();
        self.done.clear();
    }

    /// Lets go of the characters that `keep` does not want.
    #[cfg(feature = "editor")]
    pub(crate) fn retain(&mut self, keep: impl Fn(ObjectId) -> bool) {
        self.all.retain(|(id, _)| keep(*id));
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn find(&self, id: ObjectId) -> Result<usize, usize> {
        self.all.binary_search_by_key(&id, |(of, _)| *of)
    }

    /// `None` for one that plays nothing.
    pub(crate) fn of(&self, id: ObjectId) -> Option<&Animated> {
        self.find(id).ok().map(|index| &self.all[index].1)
    }

    /// The object is gone.
    pub(crate) fn remove(&mut self, id: ObjectId) {
        if let Ok(index) = self.find(id) {
            self.all.remove(index);
        }
    }

    /// Fades to `next`. If that is the loop that the layer plays, or the two, they go on where
    /// they are, at the new speed and with the new weight.
    pub(crate) fn play(&mut self, id: ObjectId, rig: &Rig, layer: AnimationLayer, next: Playing) {
        let index = self.find(id).unwrap_or_else(|index| {
            self.all.insert(index, (id, Animated::default()));
            index
        });
        let animated = &mut self.all[index].1;
        match &mut animated.layer(layer).playing {
            Some(now) if now.is_same_loop(&next) => now.follow(&next),
            _ => animated.change(rig, layer, Some(next), next.fade, self.room.get_mut()),
        }
    }

    /// Lets go of a clip. Whether the layer had one.
    pub(crate) fn stop(
        &mut self,
        id: ObjectId,
        rig: &Rig,
        layer: AnimationLayer,
        fade: f32,
    ) -> bool {
        let Ok(index) = self.find(id) else {
            return false;
        };
        let animated = &mut self.all[index].1;
        if animated.layer(layer).playing.is_none() {
            return false;
        }
        animated.change(rig, layer, None, fade, self.room.get_mut());
        if animated.is_idle() {
            self.all.remove(index);
        }
        true
    }

    /// One step. `rig_of` finds the bones of a character.
    pub(crate) fn step<'a>(&mut self, rig_of: impl Fn(ObjectId) -> Option<&'a Rig>) {
        let Self { all, done, room } = self;
        done.clear();
        all.retain_mut(|(id, animated)| {
            if animated.lower.step() {
                done.push((*id, AnimationLayer::Lower));
            }
            // Both step before one of them lets go of the pose that they make together.
            let over = [
                (AnimationLayer::Upper, animated.upper.step()),
                (AnimationLayer::Added, animated.added.step()),
            ];
            for (layer, _) in over.into_iter().filter(|(_, over)| *over) {
                done.push((*id, layer));
                let playing = animated.layer(layer).playing;
                let fade = playing.map_or(0.0, |playing| playing.fade);
                match rig_of(*id) {
                    Some(rig) => animated.change(rig, layer, None, fade, room.get_mut()),
                    None => *animated.layer(layer) = Layer::default(),
                }
            }
            !animated.is_idle()
        });
    }

    /// The clips that came to their end in the last step, in the order of the ids and of the
    /// layers.
    pub(crate) fn done(&self) -> &[(ObjectId, AnimationLayer)] {
        &self.done
    }

    /// The clip that a layer plays, and the time in it.
    pub(crate) fn playing(&self, id: ObjectId, layer: AnimationLayer) -> Option<(usize, f32)> {
        let animated = self.of(id)?;
        let layer = match layer {
            AnimationLayer::Lower => &animated.lower,
            AnimationLayer::Upper => &animated.upper,
            AnimationLayer::Added => &animated.added,
        };
        layer
            .playing
            .map(|playing| (playing.clip, playing.seconds()))
    }

    /// Where a bone is in the frame of the model.
    pub(crate) fn bone(&self, id: ObjectId, rig: &Rig, bone: usize) -> Option<Placed> {
        let mut room = self.room.take();
        place(self.of(id), rig, bone + 1, &mut room.placed);
        let placed = room.placed.get(bone).copied();
        self.room.set(room);
        placed
    }

    /// Writes what a character plays to a hash; nothing for one that plays nothing.
    pub(crate) fn hash(&self, id: ObjectId, index: u32, hasher: &mut Fnv1a64) {
        if let Some(animated) = self.of(id) {
            hasher.write(&index.to_le_bytes());
            animated.lower.hash(hasher);
            animated.upper.hash(hasher);
            animated.added.hash(hasher);
        }
    }
}
