//! Effects made of particles: sparks, dust and shards (`docs/PLAN_ENGINE_GAPS.md`, G12a).
//!
//! An effect is plain data (`Effect`); the built-in ones are named values of it. The engine
//! emits them on impacts of its own models (`impact`) and simulates the particles in the
//! fixed step. They only look: nothing here changes the physics world, is read by the
//! simulation or is in a state hash, and the randomness is its own. No window or GPU.

use glam::{Quat, Vec3};

use crate::base::{GRAVITY, Pose};
use crate::world::World;

mod impact;

use impact::{Impact, Impacts};

/// The most particles that live at once; a new one then takes the place of the oldest.
pub(crate) const MAX_PARTICLES: usize = 4096;
/// Seed of the particles' own generator after every clear.
const SEED: u64 = 0x0dd5_9a4c_11e7_b0c5;
/// Share of the speed along a surface that a bounce leaves.
const SLIDE: f32 = 0.7;
/// A particle that bounces off a surface below this speed (m/s) stays on it.
const SETTLE_SPEED: f32 = 0.6;

/// The closing speed (m/s) from which an impact raises dust, throws shards and makes
/// sparks.
const DUST_SPEED: f32 = 2.0;
const SHARD_SPEED: f32 = 3.0;
const SPARK_SPEED: f32 = 5.0;
/// The impact speed at which an effect has its full count.
const FULL_SPEED: f32 = 8.0;

/// One of the effects that the engine has and emits by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinEffect {
    /// Short bright streaks of a hard hit.
    Sparks,
    /// Soft puffs that hang and fade.
    Dust,
    /// Small pieces that fall, bounce and lie for a while.
    Shards,
}

impl BuiltinEffect {
    const ALL: [Self; 3] = [Self::Sparks, Self::Dust, Self::Shards];

    fn data(self) -> Effect {
        match self {
            Self::Sparks => SPARKS,
            Self::Dust => DUST,
            Self::Shards => SHARDS,
        }
    }
}

/// How a particle is drawn and turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A glowing streak along its path.
    Spark,
    /// A soft round puff, blended over what is behind it.
    Dust,
    /// A tumbling solid piece, lit as the scene is.
    Shard,
}

/// What an effect is: all that tells one from another.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Effect {
    /// Particles of a burst at full strength.
    pub count: u32,
    /// Least and most speed (m/s).
    pub speed: [f32; 2],
    /// Half angle of the cone around the burst's axis (rad).
    pub spread: f32,
    /// Least and most life (s).
    pub lifetime: [f32; 2],
    /// Least and most size (m): the length of a spark, the radius of a puff, a shard's side.
    pub size: [f32; 2],
    /// Colour and opacity at the start and the end of the life.
    pub colour: [[f32; 4]; 2],
    /// Share of the gravity that pulls it.
    pub gravity: f32,
    /// Share of the speed that the air takes each second.
    pub drag: f32,
    /// Share of the speed into a surface that it keeps when it bounces off.
    pub bounce: f32,
    pub shape: Shape,
}

pub(crate) const SPARKS: Effect = Effect {
    count: 28,
    speed: [2.5, 8.0],
    spread: 1.2,
    lifetime: [0.2, 0.6],
    size: [0.1, 0.24],
    colour: [[1.0, 0.92, 0.55, 1.0], [1.0, 0.35, 0.05, 1.0]],
    gravity: 1.0,
    drag: 0.6,
    bounce: 0.4,
    shape: Shape::Spark,
};

pub(crate) const DUST: Effect = Effect {
    count: 18,
    speed: [0.4, 2.2],
    spread: 1.45,
    lifetime: [0.7, 1.6],
    size: [0.2, 0.45],
    colour: [[0.55, 0.50, 0.42, 0.55], [0.60, 0.57, 0.50, 0.0]],
    gravity: 0.03,
    drag: 2.2,
    bounce: 0.0,
    shape: Shape::Dust,
};

pub(crate) const SHARDS: Effect = Effect {
    count: 22,
    speed: [1.5, 4.5],
    spread: 1.1,
    lifetime: [2.5, 4.5],
    size: [0.08, 0.2],
    colour: [[0.45, 0.30, 0.16, 1.0], [0.42, 0.28, 0.15, 1.0]],
    gravity: 1.0,
    drag: 0.1,
    bounce: 0.35,
    shape: Shape::Shard,
};

/// Where and how a burst starts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Burst {
    pub at: Vec3,
    /// The middle of the cone, of length 1.
    pub axis: Vec3,
    /// Speed that all particles have besides their own.
    pub carry: Vec3,
    /// Share of the effect's count.
    pub strength: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub rotation: Quat,
    /// Angular velocity (rad/s).
    spin: Vec3,
    pub size: f32,
    age: f32,
    life: f32,
    /// Which effect of `Particles::effects` it is of.
    effect: u16,
    resting: bool,
}

impl Particle {
    pub(crate) fn alive(&self) -> bool {
        self.age < self.life
    }
}

/// A box that particles bounce off.
struct Obstacle {
    centre: Vec3,
    rotation: Quat,
    half: Vec3,
}

/// All particles of a scene, in a fixed number of places.
pub(crate) struct Particles {
    items: Vec<Particle>,
    /// The place that the next one takes once all are used.
    next: usize,
    rng: u64,
    /// The effects that particles can be of: the built-in ones, in the order of
    /// `BuiltinEffect::ALL`.
    effects: Vec<Effect>,
    /// Filled in every step; kept to reuse the allocation.
    obstacles: Vec<Obstacle>,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next: 0,
            rng: SEED,
            effects: BuiltinEffect::ALL.map(BuiltinEffect::data).to_vec(),
            obstacles: Vec::new(),
        }
    }
}

impl Particles {
    /// Those of them that are alive, with their effects, their colour now and their age as
    /// a share of their life.
    pub(crate) fn alive(&self) -> impl Iterator<Item = (&Particle, Shape, [f32; 4])> + Clone {
        self.items.iter().filter(|p| p.alive()).map(|p| {
            let effect = &self.effects[usize::from(p.effect)];
            let [from, to] = effect.colour;
            let t = p.age / p.life;
            let colour = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
            (p, effect.shape, colour)
        })
    }

    fn clear(&mut self) {
        self.items.clear();
        self.next = 0;
        self.rng = SEED;
    }

    /// Uniform in [0, 1) (SplitMix64).
    fn unit(&mut self) -> f32 {
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
    }

    fn range(&mut self, [low, high]: [f32; 2]) -> f32 {
        low + (high - low) * self.unit()
    }

    fn cube(&mut self) -> Vec3 {
        Vec3::new(self.unit(), self.unit(), self.unit()) * 2.0 - Vec3::ONE
    }

    /// A direction within `spread` of `axis`.
    fn cone(&mut self, axis: Vec3, spread: f32) -> Vec3 {
        let cos = 1.0 - self.unit() * (1.0 - spread.cos());
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        let turn = self.unit() * std::f32::consts::TAU;
        let (side, other) = axis.any_orthonormal_pair();
        axis * cos + (side * turn.cos() + other * turn.sin()) * sin
    }

    fn push(&mut self, particle: Particle) {
        if self.items.len() < MAX_PARTICLES {
            // All the room at once, so that no later burst allocates.
            self.items.reserve_exact(MAX_PARTICLES - self.items.len());
            self.items.push(particle);
        } else {
            self.items[self.next] = particle;
            self.next = (self.next + 1) % MAX_PARTICLES;
        }
    }

    fn emit(&mut self, effect: usize, burst: &Burst) {
        let data = self.effects[effect];
        let count = (data.count as f32 * burst.strength).round() as u32;
        for _ in 0..count {
            let direction = self.cone(burst.axis, data.spread);
            let speed = self.range(data.speed);
            let position = burst.at + self.cube() * 0.08;
            let spin = self.cube() * 12.0;
            let rotation = Quat::from_scaled_axis(self.cube() * 3.0);
            let size = self.range(data.size);
            let life = self.range(data.lifetime);
            self.push(Particle {
                position,
                velocity: burst.carry + direction * speed,
                rotation,
                spin,
                size,
                age: 0.0,
                life,
                effect: effect as u16,
                resting: false,
            });
        }
    }

    /// Moves everything by `dt` seconds over the level ground at height `ground`.
    fn step(&mut self, dt: f32, ground: f32) {
        let Self {
            items,
            effects,
            obstacles,
            ..
        } = self;
        for particle in items.iter_mut().filter(|p| p.alive()) {
            particle.age += dt;
            if !particle.resting {
                fly(
                    particle,
                    &effects[usize::from(particle.effect)],
                    dt,
                    ground,
                    obstacles,
                );
            }
        }
    }
}

fn fly(particle: &mut Particle, effect: &Effect, dt: f32, ground: f32, obstacles: &[Obstacle]) {
    particle.velocity.y -= GRAVITY * effect.gravity * dt;
    particle.velocity *= (1.0 - effect.drag * dt).max(0.0);
    particle.position += particle.velocity * dt;
    let radius = match effect.shape {
        Shape::Spark => 0.01,
        Shape::Dust => particle.size * 0.5,
        Shape::Shard => particle.size * 0.4,
    };
    match effect.shape {
        Shape::Spark => {
            if let Some(direction) = particle.velocity.try_normalize() {
                particle.rotation = Quat::from_rotation_arc(Vec3::X, direction);
            }
        }
        Shape::Shard => {
            particle.rotation =
                (Quat::from_scaled_axis(particle.spin * dt) * particle.rotation).normalize();
        }
        Shape::Dust => {}
    }
    if particle.position.y < ground + radius {
        particle.position.y = ground + radius;
        bounce(particle, effect, Vec3::Y);
    }
    for obstacle in obstacles {
        let reach = obstacle.half.length() + radius;
        if particle.position.distance_squared(obstacle.centre) > reach * reach {
            continue;
        }
        let local = obstacle.rotation.inverse() * (particle.position - obstacle.centre);
        let depth = obstacle.half + Vec3::splat(radius) - local.abs();
        if depth.min_element() <= 0.0 {
            continue;
        }
        // Out through the nearest face.
        let axis = depth.min_position();
        let mut normal = Vec3::ZERO;
        normal[axis] = if local[axis] < 0.0 { -1.0 } else { 1.0 };
        let normal = obstacle.rotation * normal;
        particle.position += normal * depth[axis];
        bounce(particle, effect, normal);
    }
}

/// Turns the speed of a particle that is at a surface with the normal `normal`.
fn bounce(particle: &mut Particle, effect: &Effect, normal: Vec3) {
    let into = particle.velocity.dot(normal);
    if into >= 0.0 {
        return;
    }
    let along = particle.velocity - normal * into;
    particle.velocity = along * SLIDE - normal * into * effect.bounce;
    particle.spin *= SLIDE;
    // Only what lies on something level stays there.
    if effect.shape == Shape::Shard && normal.y > 0.9 && -into * effect.bounce < SETTLE_SPEED {
        particle.velocity = Vec3::ZERO;
        particle.resting = true;
    }
}

/// The particles of a scene and what of them is switched on. All is on at first.
pub(crate) struct Effects {
    pub(crate) particles: Particles,
    impacts: Impacts,
    all: bool,
    /// By the order of `BuiltinEffect::ALL`.
    on: [bool; 3],
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            particles: Particles::default(),
            impacts: Impacts::default(),
            all: true,
            on: [true; 3],
        }
    }
}

impl Effects {
    /// Switches the emission of all effects. Particles that live go on.
    pub(crate) fn set_all(&mut self, on: bool) {
        self.all = on;
    }

    /// Switches the emission of one built-in effect.
    pub(crate) fn set(&mut self, effect: BuiltinEffect, on: bool) {
        self.on[effect as usize] = on;
    }

    /// Forgets all particles and what touched what: the level begins.
    pub(crate) fn clear(&mut self) {
        self.particles.clear();
        self.impacts.clear();
    }

    fn emitting(&self) -> bool {
        self.all && self.on.contains(&true)
    }

    /// Before the step of `world`: takes note of how its bodies move. Reads only.
    pub(crate) fn before_step(&mut self, world: &World) {
        if self.emitting() {
            self.impacts.before_step(world);
        } else {
            self.impacts.clear();
        }
    }

    /// After the step: the bursts of its impacts, then the particles fly on. Reads the
    /// world only.
    pub(crate) fn after_step(&mut self, world: &World, dt: f32) {
        if self.emitting() {
            for &impact in self.impacts.after_step(world) {
                burst(&mut self.particles, self.on, impact);
            }
        }
        self.gather_obstacles(world);
        let ground = world.props()[0];
        let top = ground.pose().position.y + ground.half_extents().y;
        self.particles.step(dt, top);
    }

    fn gather_obstacles(&mut self, world: &World) {
        let obstacles = &mut self.particles.obstacles;
        obstacles.clear();
        let mut add = |pose: Pose, half: Vec3| {
            obstacles.push(Obstacle {
                centre: pose.position,
                rotation: pose.rotation,
                half,
            });
        };
        for prop in &world.props()[1..] {
            add(prop.pose(), prop.half_extents());
        }
        for solid in world.solids() {
            let (pose, half) = solid.block();
            add(pose, half);
        }
    }
}

/// The effects that one impact gets, by its speed.
fn burst(particles: &mut Particles, on: [bool; 3], impact: Impact) {
    let strength = (impact.speed / FULL_SPEED).clamp(0.35, 1.5);
    let axis = (impact.out * 0.5 + Vec3::Y).normalize_or(Vec3::Y);
    for effect in BuiltinEffect::ALL {
        let wanted = match effect {
            BuiltinEffect::Sparks => impact.speed >= SPARK_SPEED && impact.sparks,
            BuiltinEffect::Dust => impact.speed >= DUST_SPEED,
            BuiltinEffect::Shards => impact.speed >= SHARD_SPEED,
        };
        if !wanted || !on[effect as usize] {
            continue;
        }
        particles.emit(
            effect as usize,
            &Burst {
                at: impact.at,
                axis,
                carry: impact.carry * 0.3,
                strength,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burst_at(at: Vec3) -> Burst {
        Burst {
            at,
            axis: Vec3::Y,
            carry: Vec3::ZERO,
            strength: 1.0,
        }
    }

    #[test]
    fn there_are_never_more_particles_than_the_limit_and_no_new_room() {
        let mut particles = Particles::default();
        particles.emit(0, &burst_at(Vec3::Y));
        let room = particles.items.capacity();
        for _ in 0..400 {
            particles.emit(2, &burst_at(Vec3::Y));
        }
        assert_eq!(particles.items.len(), MAX_PARTICLES);
        assert_eq!(particles.items.capacity(), room);
        assert_eq!(particles.alive().count(), MAX_PARTICLES);
        particles.clear();
        assert_eq!(particles.alive().count(), 0);
    }

    #[test]
    fn particles_fall_stay_above_the_ground_and_the_boxes_and_die() {
        let mut particles = Particles::default();
        particles.obstacles.push(Obstacle {
            centre: Vec3::new(0.0, 0.5, 0.0),
            rotation: Quat::IDENTITY,
            half: Vec3::new(2.0, 0.5, 2.0),
        });
        particles.emit(BuiltinEffect::Shards as usize, &burst_at(Vec3::Y * 2.0));
        for _ in 0..90 {
            particles.step(1.0 / 60.0, 0.0);
            for (p, _, _) in particles.alive() {
                let over_box = p.position.x.abs() < 1.9 && p.position.z.abs() < 1.9;
                let least = if over_box { 1.0 } else { 0.0 };
                assert!(p.position.y >= least, "{}", p.position);
            }
        }
        assert!(particles.alive().any(|(p, _, _)| p.resting));
        for _ in 0..600 {
            particles.step(1.0 / 60.0, 0.0);
        }
        assert_eq!(particles.alive().count(), 0);
    }

    #[test]
    fn a_stronger_impact_gets_more_kinds_of_particles() {
        let kinds = |speed, sparks, on| {
            let mut particles = Particles::default();
            let impact = Impact {
                at: Vec3::Y,
                out: Vec3::X,
                carry: Vec3::ZERO,
                speed,
                sparks,
            };
            burst(&mut particles, on, impact);
            [Shape::Spark, Shape::Dust, Shape::Shard]
                .map(|shape| particles.alive().any(|p| p.1 == shape))
        };
        let all = [true; 3];
        assert_eq!(kinds(1.0, true, all), [false; 3]);
        assert_eq!(kinds(2.5, true, all), [false, true, false]);
        assert_eq!(kinds(4.0, true, all), [false, true, true]);
        assert_eq!(kinds(8.0, true, all), [true; 3]);
        assert_eq!(kinds(8.0, false, all), [false, true, true]);
        assert_eq!(kinds(8.0, true, [true, false, true]), [true, false, true]);
    }
}
