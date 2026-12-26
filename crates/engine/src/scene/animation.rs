//! The clips that a game plays on the models of the running level (`animation`). The bones
//! and clips come from the model files, which the simulation reads by itself, with a window
//! or without.

use glam::Quat;

use super::Scene;
use crate::animation::{MOST_SPEED, Mix, Playing};
use crate::base::Pose;
use crate::game::{AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, AnimationState};
use crate::level::quoted;
use crate::model_object;
use crate::rig::Rig;
use crate::world::ObjectId;

/// Whether a fade can take so many seconds.
fn is_fade(seconds: f32) -> bool {
    seconds.is_finite() && seconds >= 0.0
}

/// The names of a file, for an error.
pub(super) fn listed<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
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
        self.runtime.animations.stop(id, rig, layer, fade)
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
