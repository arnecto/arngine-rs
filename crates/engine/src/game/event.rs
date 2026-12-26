//! What happens in a game, as plain values.

use glam::Vec3;

use super::animation::AnimationLayer;
use crate::world::ObjectId;

/// Something that happened in one step of the simulation. The events of a step and their
/// order are the same in every run.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// The middle of an object that moves came into a zone. An object that is in one when
    /// the level begins enters it in the first step.
    ZoneEntered { zone: ObjectId, object: ObjectId },
    /// It left the zone, or one of the two is gone.
    ZoneLeft { zone: ObjectId, object: ObjectId },
    /// The time of a timer is over; the timer is gone.
    TimerDone(TimerId),
    /// A model hit something, or was hit, at a closing speed of `speed` m/s, from 2 m/s on:
    /// a new touch, so resting and sliding make none. `other` is the second object if that
    /// is a model too; the ground, an obstacle or a module's body are `None`. At most 16 in
    /// a step. The engine's own burst there has then already happened: switch it off
    /// (`set_effect`, or a file's `replaces`) to have only the game's.
    Impact {
        object: ObjectId,
        other: Option<ObjectId>,
        position: Vec3,
        speed: f32,
    },
    /// Two things began to touch: `object` is a movable model, a character or an object of a
    /// module (a car), and `other` the object it touches, `None` for something without an id
    /// (a part that came off a car). Contacts with the ground are not told, nor those of a
    /// character with what forces do not move, such as a wall. Of two movable ones, `object`
    /// has the smaller id. They count as touching from about two centimetres. No speed comes
    /// with it: `Impact` tells of hard hits.
    ContactBegan {
        object: ObjectId,
        other: Option<ObjectId>,
    },
    /// They no longer touch, or one of the two is gone (removed). The pairs that ended in a
    /// step come before those that began, each in the order of the ids.
    ContactEnded {
        object: ObjectId,
        other: Option<ObjectId>,
    },
    /// A clip that plays once came to its end (`Tick::play_animation`). In the lower layer the
    /// character stays in its last pose, in the others it begins to fade out. None comes
    /// for a clip that another one replaced or that was stopped. They are the last of a step,
    /// in the order of the ids and of the layers.
    AnimationDone {
        object: ObjectId,
        layer: AnimationLayer,
    },
    /// Something that the module reports, for example that a part came off.
    Module(ModuleEvent),
}

/// An event of a module. The module says which names it has and may offer a type of its own
/// to read them with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModuleEvent {
    /// What happened, with the name of the module before a dot: `toys.wheel_lost`.
    pub name: &'static str,
    /// To what.
    pub object: ObjectId,
    /// The other object that had to do with it, if the module knows one.
    pub other: Option<ObjectId>,
    /// Which part of the object, empty for the whole.
    pub part: &'static str,
    /// Where, in the world.
    pub position: Vec3,
    /// How much, in the unit that the module names for this event; 0 if it has none.
    pub amount: f32,
}

/// A timer that a game has started. No two timers of a run have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimerId(pub(super) u32);

impl TimerId {
    /// The number of the timer, for a script or a file.
    pub fn raw(self) -> u32 {
        self.0
    }
}
