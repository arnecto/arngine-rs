//! The clips that a game plays on the models of the running level (`animation`). The bones
//! and clips come from the model files, which the simulation reads by itself, with a window
//! or without.

use glam::Quat;

use super::Scene;
#[cfg(feature = "editor")]
use crate::animation::Animations;
use crate::animation::{MOST_SPEED, Mix, Playing};
use crate::base::Pose;
#[cfg(feature = "editor")]
use crate::editor::Clips;
use crate::game::{AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, AnimationState};
use crate::level::{LevelObject, quoted};
use crate::log;
use crate::model_library::ModelLibrary;
use crate::model_object;
use crate::rig::Rig;
#[cfg(feature = "editor")]
use crate::time::DT;
use crate::world::ObjectId;

/// How often the editor looks whether the model files have changed, in seconds.
#[cfg(feature = "editor")]
const LOOK_EVERY: f32 = 1.0;
/// A longer frame moves the preview by no more, in seconds.
#[cfg(feature = "editor")]
const LONGEST_FRAME: f32 = 0.25;

/// The clips of the level as the editor shows them, while no step runs. Apart from what the
/// simulation plays, so that looking at a level changes nothing of a run.
#[cfg(feature = "editor")]
#[derive(Default)]
pub(super) struct Preview {
    pub(super) animations: Animations,
    /// Seconds that are not a step yet.
    left: f32,
    /// Seconds since the model files were looked at.
    unlooked: f32,
}

/// Whether a fade can take so many seconds.
fn is_fade(seconds: f32) -> bool {
    seconds.is_finite() && seconds >= 0.0
}

/// The names of a file, for an error.
pub(super) fn listed<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// The clip that the level gives `object`, from its beginning, with the bones of its file.
/// `None` without one, and if the file cannot be read, which the library has reported; an
/// error if the file has no such clip, with its bones if it has some (`no_clip`).
pub(super) fn level_clip<'a>(
    library: &'a mut ModelLibrary,
    object: &LevelObject,
) -> Option<Result<(&'a Rig, Playing), Option<&'a Rig>>> {
    let model = object.values.model()?;
    let clip = model.animation.as_deref()?;
    let geometry = library.load(&model.path).geometry.as_ref().ok()?;
    let rig = geometry.rig.as_ref();
    let found = rig.and_then(|rig| {
        let index = rig.clip(clip)?;
        let (_, length) = rig.clip_facts(index)?;
        Some((rig, Playing::new((index, length), true, 1.0, 0.0, 0)))
    });
    Some(found.ok_or(rig))
}

/// Why the file of `object` cannot play the level's clip.
fn no_clip(object: &LevelObject, rig: Option<&Rig>) -> String {
    let model = object.values.model();
    let path = model.map_or("", |model| &model.path);
    let Some(rig) = rig else {
        return format!("{path} has no bones, so it stands still");
    };
    let clip = model.and_then(|model| model.animation.as_deref());
    let clip = quoted(clip.unwrap_or_default());
    let names = listed(rig.clip_names());
    format!("{path} has no clip \"{clip}\", so it stands still; it has: {names}")
}

impl Scene {
    /// Reads the model files of the level that were not read yet. A box collider is made
    /// without the file, and what a game is told of bones may not depend on whether a
    /// renderer has read it.
    pub(crate) fn read_models(&mut self) {
        for object in self.runtime.models(&self.layout) {
            if let Some(model) = object.object.values.model() {
                self.library.load(&model.path);
            }
        }
    }

    /// Moves the preview of the editor on by `seconds`: each model of the level with a clip
    /// loops it, from the beginning of the preview or from when it got the clip. Now and
    /// then it looks whether the model files have changed (`reread_models`).
    #[cfg(feature = "editor")]
    pub(super) fn step_preview(&mut self, seconds: f32) {
        self.preview.unlooked += seconds;
        if self.preview.unlooked >= LOOK_EVERY {
            self.preview.unlooked = 0.0;
            self.reread_models();
        }
        let layout = &self.layout;
        let clip = |id| layout.get(id)?.object.values.model()?.animation.as_ref();
        self.preview.animations.retain(|id| clip(id).is_some());
        for object in &self.layout.models {
            // A clip that goes on stays where it is; a clip that is gone was reported when
            // the level got it.
            if let Some(Ok((rig, playing))) = level_clip(&mut self.library, &object.object) {
                let layer = AnimationLayer::Lower;
                self.preview.animations.play(object.id, rig, layer, playing);
            }
        }
        self.preview.left += seconds.clamp(0.0, LONGEST_FRAME);
        while self.preview.left >= DT {
            self.preview.left -= DT;
            // Loops alone: none of them ends.
            self.preview.animations.step(|_| None);
        }
    }

    /// The next preview begins anew.
    #[cfg(feature = "editor")]
    pub(super) fn end_preview(&mut self) {
        self.preview.animations.clear();
        self.preview.left = 0.0;
    }

    /// Reads the model files that have changed, appeared or gone again. The models that show
    /// one begin their level's clip anew, and lose what a game played on them: the file may
    /// have other bones and clips now. Their bodies stay as they are.
    #[cfg(feature = "editor")]
    pub(super) fn reread_models(&mut self) {
        let changed = self.library.forget_changed();
        if changed.is_empty() {
            return;
        }
        let shows: Vec<(ObjectId, std::sync::Arc<str>)> = self
            .runtime
            .models(&self.layout)
            .filter_map(|object| {
                let path = &object.object.values.model()?.path;
                changed.contains(path).then(|| (object.id, path.clone()))
            })
            .collect();
        for (id, path) in shows {
            self.library.load(&path);
            self.start_level_clip(id);
        }
        self.end_preview();
    }

    /// The clips that the model `id` can be given: its own and the names of its file.
    /// `None` for another object, and for a model without bones that has none.
    #[cfg(feature = "editor")]
    pub(super) fn clips(&mut self, id: ObjectId) -> Option<Clips> {
        let model = self.layout.get(id)?.object.values.model()?;
        let current = model.animation.clone();
        let geometry = self.library.load(&model.path).geometry.as_ref().ok();
        let rig = geometry.and_then(|geometry| geometry.rig.as_ref());
        let mut names: Vec<String> = Vec::new();
        for name in rig.into_iter().flat_map(Rig::clip_names) {
            // A clip that a level cannot name is not offered; of two of one name the first
            // is played.
            if model_object::is_clip_name(name) && !names.iter().any(|known| known == name) {
                names.push(name.to_string());
            }
        }
        (current.is_some() || !names.is_empty()).then_some(Clips { current, names })
    }

    /// Begins the clip that the level gives the object `id`, in place of what it plays. A
    /// clip that its file does not have is reported, and the model stands still.
    pub(super) fn start_level_clip(&mut self, id: ObjectId) {
        self.runtime.animations.remove(id);
        let Some(object) = self.layout.get(id) else {
            return;
        };
        match level_clip(&mut self.library, &object.object) {
            Some(Ok((rig, playing))) => {
                let layer = AnimationLayer::Lower;
                self.runtime.animations.play(id, rig, layer, playing);
            }
            Some(Err(rig)) => {
                let why = no_clip(&object.object, rig);
                let name = object.object.name();
                log::warning("level", format_args!("{name}: {why}"));
            }
            None => {}
        }
    }

    /// `start_level_clip` for all models of the level, and nothing else plays.
    pub(super) fn start_level_clips(&mut self) {
        self.runtime.animations.clear();
        for index in 0..self.layout.models.len() {
            self.start_level_clip(self.layout.models[index].id);
        }
    }

    /// The bones of the model `id`; `None` for another object, a model without bones and one
    /// whose file was not read or is broken.
    fn rig(&self, id: ObjectId) -> Option<&Rig> {
        self.library
            .rig(&self.find(id)?.object.values.model()?.path)
    }

    /// See `Tick::play_animation`.
    pub(crate) fn play_animation(
        &mut self,
        id: ObjectId,
        clip: &str,
        play: &AnimationPlay,
    ) -> Result<(), String> {
        let layer = match play.from_bone {
            None => AnimationLayer::Lower,
            Some(_) => AnimationLayer::Upper,
        };
        self.begin_clip(id, layer, clip, play, 1.0)
    }

    /// See `Tick::add_animation`.
    pub(crate) fn add_animation(
        &mut self,
        id: ObjectId,
        clip: &str,
        add: &AnimationAdd,
    ) -> Result<(), String> {
        let AnimationAdd {
            weight,
            fade,
            looped,
            speed,
            from_bone,
        } = *add;
        let play = AnimationPlay {
            fade,
            looped,
            speed,
            from_bone,
            blend: None,
        };
        self.begin_clip(id, AnimationLayer::Added, clip, &play, weight)
    }

    fn begin_clip(
        &mut self,
        id: ObjectId,
        layer: AnimationLayer,
        clip: &str,
        play: &AnimationPlay,
        weight: f32,
    ) -> Result<(), String> {
        let failed = |why: &str| format!("playing \"{}\": {why}", quoted(clip));
        let AnimationPlay {
            fade,
            looped,
            speed,
            from_bone,
            blend,
        } = *play;
        if !(-MOST_SPEED..=MOST_SPEED).contains(&speed) {
            return Err(failed("the speed must be from -4 to 4"));
        }
        if !is_fade(fade) {
            return Err(failed("the fade must be 0 seconds or more"));
        }
        let weights = [weight, blend.map_or(0.0, |blend| blend.weight)];
        if !weights.iter().all(|weight| (0.0..=1.0).contains(weight)) {
            return Err(failed("the weight must be from 0 to 1"));
        }
        if blend.is_some() && !looped {
            return Err(failed("only loops can be mixed"));
        }
        let object = self.runtime.find(&self.layout, id);
        let model = object.and_then(|object| object.object.values.model());
        let path = &model.ok_or_else(|| failed("there is no such model"))?.path;
        let geometry = self.library.load(path).geometry.as_ref();
        let geometry = geometry.map_err(|why| failed(&format!("{path}: {why}")))?;
        let rig = geometry.rig.as_ref();
        let rig = rig.ok_or_else(|| failed(&format!("{path} has no bones")))?;
        // The number of a clip and its length.
        let found = |name: &str| {
            let index = rig.clip(name);
            let facts = index.and_then(|index| Some((index, rig.clip_facts(index)?.1)));
            facts.ok_or_else(|| {
                let (name, names) = (quoted(name), listed(rig.clip_names()));
                failed(&format!("{path} has no clip \"{name}\", only: {names}"))
            })
        };
        let first = match from_bone {
            None => 0,
            Some(name) => rig.bone(name).ok_or_else(|| {
                let (name, names) = (quoted(name), listed(rig.bone_names()));
                failed(&format!("{path} has no bone \"{name}\", only: {names}"))
            })?,
        };
        let mix = match blend {
            None => None,
            Some(AnimationBlend { clip, weight }) => Some(Mix::new(found(clip)?, weight)),
        };
        let next = Playing::new(found(clip)?, looped, speed, fade, first);
        let next = next.mixed(mix).weighed(weight);
        self.runtime.animations.play(id, rig, layer, next);
        self.runtime.played = true;
        Ok(())
    }

    /// See `Tick::stop_animation`.
    pub(crate) fn stop_animation(
        &mut self,
        id: ObjectId,
        layer: AnimationLayer,
        fade: f32,
    ) -> bool {
        let object = self.runtime.find(&self.layout, id);
        let model = object.and_then(|object| object.object.values.model());
        let rig = model.and_then(|model| self.library.rig(&model.path));
        let Some(rig) = rig.filter(|_| is_fade(fade)) else {
            return false;
        };
        let stopped = self.runtime.animations.stop(id, rig, layer, fade);
        self.runtime.played |= stopped;
        stopped
    }

    /// See `Tick::animation`.
    pub(crate) fn animation(
        &self,
        id: ObjectId,
        layer: AnimationLayer,
    ) -> Option<AnimationState<'_>> {
        let (clip, time) = self.runtime.animations.playing(id, layer)?;
        let (clip, length) = self.rig(id)?.clip_facts(clip)?;
        Some(AnimationState { clip, time, length })
    }

    /// See `Tick::bone_pose`.
    pub(crate) fn bone_pose(&self, id: ObjectId, bone: &str) -> Option<Pose> {
        let rig = self.rig(id)?;
        let placed = self.runtime.animations.bone(id, rig, rig.bone(bone)?)?;
        let Pose { position, rotation } = self.pose(id)?;
        let scale = model_object::scale(&self.find(id)?.object.values);
        let turn: Quat = rotation * placed.turn;
        Some(Pose {
            position: position + rotation * (placed.matrix.w_axis.truncate() * scale),
            rotation: turn.normalize(),
        })
    }

    /// The clips that came to their end in the last step.
    pub(crate) fn animations_done(&self) -> &[(ObjectId, AnimationLayer)] {
        self.runtime.animations.done()
    }

    /// One step of all clips.
    pub(super) fn step_animations(&mut self) {
        let mut animations = std::mem::take(&mut self.runtime.animations);
        animations.step(|id| self.rig(id));
        self.runtime.animations = animations;
    }
}
