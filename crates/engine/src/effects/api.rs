//! What a game says about effects: plain values with the engine's math types only
//! (`docs/EFFECTS.md`).

use glam::Vec3;

use crate::world::ObjectId;

/// How a particle is drawn and turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleShape {
    /// A glowing streak along its path.
    Spark,
    /// A soft round puff, blended over what is behind it.
    Dust,
    /// A tumbling solid piece, lit as the scene is.
    Shard,
}

/// A game's own rule for how particles change while they live: a plain function, called once
/// in every step for every living particle of its effect. It cannot hold anything of the game
/// and is given nothing but the particle, so it cannot change a run.
pub type Behaviour = fn(&mut ParticleView);

/// What an effect is: all that tells one from another. Start from one of the built-in ones:
/// `Effect { count: 80, ..Effect::DUST }`.
#[derive(Clone, Copy, Debug)]
pub struct Effect {
    /// Particles of a burst at full strength.
    pub count: u32,
    /// Least and most speed (m/s).
    pub speed: [f32; 2],
    /// Half angle of the cone around the burst's direction (rad).
    pub spread: f32,
    /// Least and most life (s).
    pub lifetime: [f32; 2],
    /// Least and most size (m): the length of a spark, the radius of a puff, a shard's side.
    pub size: [f32; 2],
    /// Red, green, blue (linear light) and opacity at the start and the end of the life.
    pub colour: [[f32; 4]; 2],
    /// Share of the gravity that pulls it.
    pub gravity: f32,
    /// Share of the speed that the air takes each second.
    pub drag: f32,
    /// Share of the speed into a surface that it keeps when it bounces off.
    pub bounce: f32,
    pub shape: ParticleShape,
    /// What else happens to each particle in every step.
    pub behaviour: Option<Behaviour>,
}

impl Effect {
    /// The built-in sparks, as they are without an effect file.
    pub const SPARKS: Self = Self {
        count: 28,
        speed: [2.5, 8.0],
        spread: 1.2,
        lifetime: [0.2, 0.6],
        size: [0.1, 0.24],
        colour: [[1.0, 0.92, 0.55, 1.0], [1.0, 0.35, 0.05, 1.0]],
        gravity: 1.0,
        drag: 0.6,
        bounce: 0.4,
        shape: ParticleShape::Spark,
        behaviour: None,
    };

    /// The built-in dust.
    pub const DUST: Self = Self {
        count: 18,
        speed: [0.4, 2.2],
        spread: 1.45,
        lifetime: [0.7, 1.6],
        size: [0.2, 0.45],
        colour: [[0.55, 0.50, 0.42, 0.55], [0.60, 0.57, 0.50, 0.0]],
        gravity: 0.03,
        drag: 2.2,
        bounce: 0.0,
        shape: ParticleShape::Dust,
        behaviour: None,
    };

    /// The built-in shards.
    pub const SHARDS: Self = Self {
        count: 22,
        speed: [1.5, 4.5],
        spread: 1.1,
        lifetime: [2.5, 4.5],
        size: [0.08, 0.2],
        colour: [[0.45, 0.30, 0.16, 1.0], [0.42, 0.28, 0.15, 1.0]],
        gravity: 1.0,
        drag: 0.1,
        bounce: 0.35,
        shape: ParticleShape::Shard,
        behaviour: None,
    };

    /// Whether every number of it is one.
    pub(super) fn is_finite(&self) -> bool {
        let ranges = [self.speed, self.lifetime, self.size];
        let colours = self.colour.iter().flatten();
        let singles = [self.spread, self.gravity, self.drag, self.bounce];
        let numbers = ranges.iter().flatten().chain(colours);
        numbers.chain(&singles).all(|number| number.is_finite())
    }
}

/// One living particle, as a `Behaviour` sees it. `position` and `velocity` stay as the
/// function leaves them. `size` and `colour` are in every step again what the effect says,
/// so that the function can set or scale them from `progress` without piling up.
pub struct ParticleView {
    pub position: Vec3,
    pub velocity: Vec3,
    pub size: f32,
    pub colour: [f32; 4],
    pub(super) origin: Vec3,
    pub(super) age: f32,
    pub(super) lifetime: f32,
    pub(super) random: f32,
    pub(super) dt: f32,
}

impl ParticleView {
    /// Where its burst was emitted.
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    /// Seconds since it was born.
    pub fn age(&self) -> f32 {
        self.age
    }

    /// Seconds that it lives in all.
    pub fn lifetime(&self) -> f32 {
        self.lifetime
    }

    /// Its age as a share of its life, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.age / self.lifetime
    }

    /// A number in [0, 1) that is this particle's own, to make it differ from its
    /// neighbours.
    pub fn random(&self) -> f32 {
        self.random
    }

    /// Seconds of one step.
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Ends its life now.
    pub fn kill(&mut self) {
        self.age = self.lifetime;
    }
}

/// One burst that a game asks for, and what differs in it from its effect:
/// `Emission { count: Some(80), ..Emission::at(position) }`.
#[derive(Clone, Copy, Debug)]
pub struct Emission {
    /// Where, in the world.
    pub at: Vec3,
    /// The middle of the cone, of any length; up if it has none.
    pub direction: Vec3,
    /// Speed (m/s) that all particles have besides their own.
    pub velocity: Vec3,
    /// Particles, in place of the effect's count.
    pub count: Option<u32>,
    /// Colour at the start and the end of the life, in place of the effect's.
    pub colour: Option<[[f32; 4]; 2]>,
    /// Factor on the effect's speed.
    pub speed_scale: f32,
    /// Factor on the effect's size.
    pub size_scale: f32,
    /// A behaviour in place of the effect's, for example for an effect of a file.
    pub behaviour: Option<Behaviour>,
}

impl Emission {
    /// A burst upwards from `at`, all else as the effect has it.
    pub fn at(at: Vec3) -> Self {
        Self {
            at,
            direction: Vec3::Y,
            velocity: Vec3::ZERO,
            count: None,
            colour: None,
            speed_scale: 1.0,
            size_scale: 1.0,
            behaviour: None,
        }
    }
}

/// Particles that keep coming: from a point or from an object, for a time or until stopped.
#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    /// Where and how. With `on`, `at` and `direction` are in the object's own frame and turn
    /// with it. `count` is not used: `rate` says how many.
    pub emission: Emission,
    /// Particles in a second.
    pub rate: f32,
    /// The object or zone that it is on. The emitter ends when that is gone.
    pub on: Option<ObjectId>,
    /// Seconds of the simulation that it runs; `None` until it is stopped.
    pub seconds: Option<f32>,
}

impl Emitter {
    /// An emitter upwards from the point `at` of the world, until it is stopped.
    pub fn at(at: Vec3, rate: f32) -> Self {
        Self {
            emission: Emission::at(at),
            rate,
            on: None,
            seconds: None,
        }
    }
}

/// An emitter that a game has started. No two emitters of a run have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmitterId(pub(super) u32);

impl EmitterId {
    /// Its number, for the list of calls of scripts.
    pub(crate) fn raw(self) -> u32 {
        self.0
    }

    /// The emitter of a number that `raw` gave.
    pub(crate) fn from_raw(number: u32) -> Self {
        Self(number)
    }
}
