//! Effects made of particles: sparks, dust and shards (`docs/PLAN_ENGINE_GAPS.md`, G12a).
//!
//! An effect is plain data (`Effect`); the built-in ones are named values of it. The engine
//! emits them on impacts of its own models (`impact`) and simulates the particles in the
//! fixed step. They only look: nothing here changes the physics world, is read by the
//! simulation or is in a state hash, and the randomness is its own. No window or GPU.

use glam::{Quat, Vec3};

use crate::base::{GRAVITY, Pose};
use crate::world::World;

mod api;
mod game;
mod impact;
mod library;

use std::path::Path;

pub use api::{Behaviour, Effect, Emission, Emitter, EmitterId, ParticleShape, ParticleView};
use game::Running;
pub(crate) use impact::Impact;
use impact::Impacts;
pub(crate) use library::EFFECTS_DIR;
use library::{Definition, Library};

use crate::world::ObjectId;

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
            Self::Sparks => Effect::SPARKS,
            Self::Dust => Effect::DUST,
            Self::Shards => Effect::SHARDS,
        }
    }
}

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
    /// Its size now.
    pub size: f32,
    /// The size that it was born with.
    born_size: f32,
    /// Its colour and opacity now.
    colour: [f32; 4],
    /// Where its burst was.
    origin: Vec3,
    /// A number of its own in [0, 1).
    random: f32,
    age: f32,
    life: f32,
    /// The effect it is of, as that was when it was emitted: a file read again changes no
    /// particle that lives.
    effect: Effect,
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
    /// Whether the thing fills the box. The box of a mesh or a hull may hold empty room, such
    /// as a whole walled map: particles that are born in there pass it by.
    filled: bool,
}

/// The number in [0, 1) that the state `z` of the generator stands for.
fn fraction(mut z: u64) -> f32 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
}

/// All particles of a scene, in a fixed number of places.
pub(crate) struct Particles {
    items: Vec<Particle>,
    /// The place that the next one takes once all are used.
    next: usize,
    /// How many were born since the last step: no more than there are places, however
    /// many impacts and effects ask for.
    born: usize,
    rng: u64,
    /// Filled in every step; kept to reuse the allocation.
    obstacles: Vec<Obstacle>,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next: 0,
            born: 0,
            rng: SEED,
            obstacles: Vec::new(),
        }
    }
}

impl Particles {
    /// Those of them that are alive, with their effects, their colour now and their age as
    /// a share of their life.
    pub(crate) fn alive(
        &self,
    ) -> impl Iterator<Item = (&Particle, ParticleShape, [f32; 4])> + Clone {
        let alive = self.items.iter().filter(|p| p.alive());
        alive.map(|p| (p, p.effect.shape, p.colour))
    }

    fn clear(&mut self) {
        self.items.clear();
        self.next = 0;
        self.born = 0;
        self.rng = SEED;
    }

    /// Uniform in [0, 1) (SplitMix64).
    fn unit(&mut self) -> f32 {
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        fraction(self.rng)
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

    fn emit(&mut self, data: Effect, burst: &Burst) {
        let count = (data.count as f32 * burst.strength).round() as usize;
        let count = count.min(MAX_PARTICLES - self.born);
        self.born += count;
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
                born_size: size,
                colour: data.colour[0],
                origin: burst.at,
                // Takes nothing from the sequence of the others.
                random: fraction(self.rng ^ 0x5bf0_3635),
                age: 0.0,
                life,
                effect: data,
                resting: false,
            });
        }
    }

    /// Moves everything by `dt` seconds over the level ground at height `ground`.
    fn step(&mut self, dt: f32, ground: f32) {
        self.born = 0;
        let Self {
            items, obstacles, ..
        } = self;
        for particle in items.iter_mut().filter(|p| p.alive()) {
            particle.age += dt;
            animate(particle, dt);
            if particle.alive() && !particle.resting {
                fly(particle, dt, ground, obstacles);
            }
        }
    }
}

/// The colour and size of a particle at its age, and what its effect's behaviour does.
fn animate(particle: &mut Particle, dt: f32) {
    if !particle.alive() {
        return;
    }
    let [from, to] = particle.effect.colour;
    let t = particle.age / particle.life;
    particle.colour = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
    particle.size = particle.born_size;
    let Some(behaviour) = particle.effect.behaviour else {
        return;
    };
    let mut view = ParticleView {
        position: particle.position,
        velocity: particle.velocity,
        size: particle.size,
        colour: particle.colour,
        origin: particle.origin,
        age: particle.age,
        lifetime: particle.life,
        random: particle.random,
        dt,
    };
    behaviour(&mut view);
    let finite = view.position.is_finite()
        && view.velocity.is_finite()
        && view.size.is_finite()
        && view.colour.iter().all(|part| part.is_finite());
    if !finite {
        particle.age = particle.life;
        return;
    }
    // One that lies and is moved flies again.
    if view.position != particle.position || view.velocity != particle.velocity {
        particle.resting = false;
    }
    particle.age = view.age;
    particle.position = view.position;
    particle.velocity = view.velocity;
    particle.size = view.size.max(0.0);
    particle.colour = view.colour;
}

fn fly(particle: &mut Particle, dt: f32, ground: f32, obstacles: &[Obstacle]) {
    let effect = particle.effect;
    particle.velocity.y -= GRAVITY * effect.gravity * dt;
    particle.velocity *= (1.0 - effect.drag * dt).max(0.0);
    particle.position += particle.velocity * dt;
    let radius = match effect.shape {
        ParticleShape::Spark => 0.01,
        ParticleShape::Dust => particle.size * 0.5,
        ParticleShape::Shard => particle.size * 0.4,
    };
    match effect.shape {
        ParticleShape::Spark => {
            if let Some(direction) = particle.velocity.try_normalize() {
                particle.rotation = Quat::from_rotation_arc(Vec3::X, direction);
            }
        }
        ParticleShape::Shard => {
            particle.rotation =
                (Quat::from_scaled_axis(particle.spin * dt) * particle.rotation).normalize();
        }
        ParticleShape::Dust => {}
    }
    if particle.position.y < ground + radius {
        particle.position.y = ground + radius;
        bounce(particle, &effect, Vec3::Y);
    }
    for obstacle in obstacles {
        let born = obstacle.rotation.inverse() * (particle.origin - obstacle.centre);
        if !obstacle.filled && born.abs().cmplt(obstacle.half).all() {
            continue;
        }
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
        bounce(particle, &effect, normal);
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
    if effect.shape == ParticleShape::Shard
        && normal.y > 0.9
        && -into * effect.bounce < SETTLE_SPEED
    {
        particle.velocity = Vec3::ZERO;
        particle.resting = true;
    }
}

/// The particles of a scene and what of them is switched on. All is on at first.
pub(crate) struct Effects {
    pub(crate) particles: Particles,
    impacts: Impacts,
    library: Library,
    /// The effects that the game has named in code.
    code: Vec<(String, Effect)>,
    emitters: Vec<Running>,
    /// How many emitters have been started.
    started: u32,
    all: bool,
    /// By the order of `BuiltinEffect::ALL`.
    on: [bool; 3],
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            particles: Particles::default(),
            impacts: Impacts::default(),
            library: Library::default(),
            code: Vec::new(),
            emitters: Vec::new(),
            started: 0,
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

    /// Forgets all particles, emitters and what touched what: the level begins. The
    /// effects named in code stay.
    pub(crate) fn clear(&mut self) {
        self.emitters.clear();
        self.particles.clear();
        self.impacts.clear();
    }

    /// Forgets what a game has switched and named: the game is over.
    #[cfg(feature = "editor")]
    pub(crate) fn forget_game(&mut self) {
        self.code.clear();
        (self.all, self.on) = (true, [true; 3]);
    }

    /// Reads the effect files of `assets` as they are now (`library`).
    pub(crate) fn load(&mut self, assets: Option<&Path>) {
        self.library.load(assets);
    }

    /// Whether everything that the engine emits by itself is on.
    #[cfg(all(test, feature = "editor"))]
    pub(crate) fn emits_by_itself(&self) -> bool {
        self.all && self.on == [true; 3]
    }

    fn emitting(&self) -> bool {
        self.all && (self.on.contains(&true) || !self.library.own.is_empty())
    }

    /// Before the step of `world`: takes note of how its bodies move. Reads only.
    pub(crate) fn before_step(&mut self, world: &World) {
        // Also while all is switched off: a game hears of impacts.
        self.impacts.before_step(world);
    }

    /// The impacts of the last step, whatever is switched on.
    pub(crate) fn impacts(&self) -> &[Impact] {
        self.impacts.found()
    }

    /// After the step: the bursts of its impacts, then the particles fly on. Reads the
    /// world only. `model` gives the file of an object that is a model.
    pub(crate) fn after_step<'a>(
        &mut self,
        world: &World,
        dt: f32,
        model: impl Fn(ObjectId) -> Option<&'a str>,
    ) {
        let emitting = self.emitting();
        for &impact in self.impacts.after_step(world) {
            if emitting {
                let models = impact.models.map(|id| id.and_then(&model));
                burst(&mut self.particles, &self.library, self.on, impact, models);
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
        let mut add = |pose: Pose, half: Vec3, filled: bool| {
            obstacles.push(Obstacle {
                centre: pose.position,
                rotation: pose.rotation,
                half,
                filled,
            });
        };
        for prop in &world.props()[1..] {
            add(prop.pose(), prop.half_extents(), true);
        }
        for solid in world.solids() {
            let (pose, half) = solid.block();
            add(pose, half, solid.fills_block());
        }
    }
}

/// The effects that one impact gets: those whose trigger it meets. `models` are the files of
/// the models that take part in it.
fn burst(
    particles: &mut Particles,
    library: &Library,
    on: [bool; 3],
    impact: Impact,
    models: [Option<&str>; 2],
) {
    let burst = Burst {
        at: impact.at,
        axis: (impact.out * 0.5 + Vec3::Y).normalize_or(Vec3::Y),
        carry: impact.carry * 0.3,
        strength: (impact.speed / FULL_SPEED).clamp(0.35, 1.5),
    };
    let fires = |definition: &Definition| {
        definition.trigger.as_ref().is_some_and(|trigger| {
            let model = trigger.model.as_deref();
            impact.speed >= trigger.min_speed
                && model.is_none_or(|model| models.contains(&Some(model)))
                && (definition.effect.shape != ParticleShape::Spark || impact.sparks)
        })
    };
    let own = || library.own.iter().map(|(_, d)| d).filter(|d| fires(d));
    let mut replaced = [false; 3];
    for trigger in own().filter_map(|d| d.trigger.as_ref()) {
        replaced = std::array::from_fn(|i| replaced[i] || trigger.replaces[i]);
    }
    for (i, definition) in library.builtins.iter().enumerate() {
        if on[i] && !replaced[i] && fires(definition) {
            particles.emit(definition.effect, &burst);
        }
    }
    for definition in own() {
        particles.emit(definition.effect, &burst);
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
        particles.emit(Effect::SPARKS, &burst_at(Vec3::Y));
        let room = particles.items.capacity();
        // One step gives no more births than there are places.
        for _ in 0..400 {
            particles.emit(Effect::SHARDS, &burst_at(Vec3::Y));
        }
        assert_eq!(particles.born, MAX_PARTICLES);
        particles.born = 0;
        for _ in 0..400 {
            particles.emit(Effect::SHARDS, &burst_at(Vec3::Y));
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
            filled: true,
        });
        particles.emit(Effect::SHARDS, &burst_at(Vec3::Y * 2.0));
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
    fn the_empty_room_of_a_mesh_does_not_push_particles_out() {
        let mut particles = Particles::default();
        particles.obstacles.push(Obstacle {
            centre: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            half: Vec3::new(20.0, 3.0, 20.0),
            filled: false,
        });
        particles.emit(Effect::DUST, &burst_at(Vec3::Y * 1.5));
        particles.step(1.0 / 60.0, 0.0);
        assert!(particles.alive().count() > 0);
        for (p, _, _) in particles.alive() {
            assert!((p.position.y - 1.5).abs() < 0.5, "{}", p.position);
        }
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
                models: [None; 2],
            };
            burst(&mut particles, &Library::default(), on, impact, [None; 2]);
            [
                ParticleShape::Spark,
                ParticleShape::Dust,
                ParticleShape::Shard,
            ]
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

    fn own(name: &str, text: &str) -> (String, Definition) {
        let (definition, _) = library::parse(name, text.as_bytes()).expect("good");
        (name.to_string(), definition)
    }

    #[test]
    fn an_own_effect_is_emitted_by_its_trigger_beside_or_instead_of_the_built_in_ones() {
        let mut library = Library::default();
        library.own = vec![
            own(
                "red",
                r#"{"shape": "dust", "count": 8,
                        "trigger": {"min_speed": 6, "model": "a.glb", "replaces": ["dust"]}}"#,
            ),
            // Nothing emits it.
            own("idle", r#"{"shape": "shard"}"#),
        ];
        let counts = |speed, model: &'static str, on| {
            let mut particles = Particles::default();
            let impact = Impact {
                at: Vec3::Y,
                out: Vec3::X,
                carry: Vec3::ZERO,
                speed,
                sparks: true,
                models: [None; 2],
            };
            burst(&mut particles, &library, on, impact, [None, Some(model)]);
            [
                ParticleShape::Spark,
                ParticleShape::Dust,
                ParticleShape::Shard,
            ]
            .map(|shape| particles.alive().filter(|p| p.1 == shape).count())
        };
        let [sparks, dust, shards] =
            [Effect::SPARKS, Effect::DUST, Effect::SHARDS].map(|e| e.count as usize);
        let all = [true; 3];
        // At full strength: the own puffs in place of the built-in dust.
        assert_eq!(counts(8.0, "a.glb", all), [sparks, 8, shards]);
        // Another model, or too slow for it.
        assert_eq!(counts(8.0, "b.glb", all), [sparks, dust, shards]);
        assert!(counts(5.0, "a.glb", all)[1] > 8);
        // The switches of the built-in effects leave it.
        assert_eq!(counts(8.0, "a.glb", [false; 3]), [0, 8, 0]);
    }
}
