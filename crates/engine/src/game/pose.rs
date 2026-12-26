//! A way to see a skinned model in a pose, until animations play (step A3 of
//! `docs/PLAN_ANIMATION.md`).

use super::{Error, Tick};
use crate::world::ObjectId;

/// Shows the skinned model `object` as the clip `clip` of its file has it `time` seconds
/// after the beginning; beyond the last key it stays as at that one. Without this it stands
/// as its file has it. It lasts until the object is removed or the level begins again.
///
/// **Not part of the game API**, for programs that check the engine: only the picture
/// changes, so the simulation, its hash and the questions of a game know nothing of the
/// pose. `Tick::play_animation` of step A3 replaces it.
///
/// An error for an object that is no model with bones, a clip that its file has not, or a
/// time that is no number.
pub fn show_pose(cx: &mut Tick, object: ObjectId, clip: &str, time: f32) -> Result<(), Error> {
    Ok(cx.app.scene_mut().show_pose(object, clip, time)?)
}
