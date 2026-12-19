//! Deterministic fixed-step simulation (slice spec sections 3.4 and 3.5).
//!
//! This module has no window, GPU or wall-clock dependency, so it can run headless
//! (`--ticks <n> --headless-hash`). The only time input is the fixed step `DT`.

use glam::Vec3;
use hecs::World;

use crate::physics::Physics;

/// Fixed simulation timestep: 1/60 s.
pub const DT: f32 = 1.0 / 60.0;
/// At most this many steps run per rendered frame; excess accumulated time is dropped.
pub const MAX_STEPS_PER_FRAME: u32 = 5;
/// PRNG seed from the spec.
pub const SEED: u64 = 12345;
/// Default entity count from the spec.
pub const DEFAULT_ENTITIES: u32 = 10_000;
/// Half the side of the cube the entities live in (side 100, centred at the origin).
pub const HALF_EXTENT: f32 = 50.0;

/// xorshift64* PRNG, exactly as documented in `docs/EXPERIMENT.md` section 3.5.
pub struct XorShift64Star {
    state: u64,
}

impl XorShift64Star {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform value in [0, 1): the top 24 bits divided by 2^24.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / 16_777_216.0
    }
}

/// Spawn order of an entity. hecs iteration order is not guaranteed to match insertion
/// order, so anything order-sensitive (the state hash) sorts by this index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpawnIndex(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position(pub Vec3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity(pub Vec3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(pub f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint(pub Vec3);

/// The simulation: entity world plus the number of steps taken so far.
pub struct Simulation {
    pub world: World,
    ticks: u64,
    entity_count: u32,
    /// Rigid-body physics (`--physics`). `None` keeps the original kinematic bounce.
    physics: Option<Physics>,
}

impl Simulation {
    /// Spawns `entity_count` entities from the seeded PRNG.
    ///
    /// Per entity, in spawn order, values are drawn in this order: position x, y, z,
    /// velocity x, y, z, scale, tint r, g, b.
    pub fn new(entity_count: u32) -> Self {
        let mut rng = XorShift64Star::new(SEED);
        let mut world = World::new();
        for index in 0..entity_count {
            let position = Vec3::new(
                (rng.next_f32() - 0.5) * 100.0,
                (rng.next_f32() - 0.5) * 100.0,
                (rng.next_f32() - 0.5) * 100.0,
            );
            let velocity = Vec3::new(
                (rng.next_f32() - 0.5) * 10.0,
                (rng.next_f32() - 0.5) * 10.0,
                (rng.next_f32() - 0.5) * 10.0,
            );
            let scale = 0.5 + rng.next_f32();
            let tint = Vec3::new(
                0.3 + 0.7 * rng.next_f32(),
                0.3 + 0.7 * rng.next_f32(),
                0.3 + 0.7 * rng.next_f32(),
            );
            world.spawn((
                SpawnIndex(index),
                Position(position),
                Velocity(velocity),
                Scale(scale),
                Tint(tint),
            ));
        }
        Self {
            world,
            ticks: 0,
            entity_count,
            physics: None,
        }
    }

    /// Same spawn as `new`, then each entity becomes a rapier ball (see `physics`).
    pub fn with_physics(entity_count: u32) -> Self {
        let mut sim = Self::new(entity_count);
        sim.physics = Some(Physics::new(&sim.world));
        sim
    }

    /// The physics world, if `--physics` is on.
    pub fn physics(&self) -> Option<&Physics> {
        self.physics.as_ref()
    }

    pub fn entity_count(&self) -> u32 {
        self.entity_count
    }

    /// Number of fixed steps run so far.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Simulation time in seconds (tick count times `DT`), used for the camera orbit.
    pub fn time(&self) -> f32 {
        self.ticks as f32 * DT
    }

    /// Runs one fixed step.
    pub fn step(&mut self) {
        match &mut self.physics {
            Some(physics) => physics.step(&mut self.world),
            None => movement_system(&mut self.world, DT),
        }
        self.ticks += 1;
    }

    /// FNV-1a 64-bit hash over every entity in spawn order: the little-endian bytes of
    /// the f32 bits of position x, y, z, then velocity x, y, z.
    pub fn state_hash(&self) -> u64 {
        let mut entries: Vec<(SpawnIndex, Vec3, Vec3)> = self
            .world
            .query::<(&SpawnIndex, &Position, &Velocity)>()
            .iter()
            .map(|(index, position, velocity)| (*index, position.0, velocity.0))
            .collect();
        entries.sort_unstable_by_key(|(index, _, _)| *index);
        let mut hasher = Fnv1a64::new();
        for (_, position, velocity) in &entries {
            for value in position.to_array().iter().chain(velocity.to_array().iter()) {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
        hasher.finish()
    }
}

/// Moves every entity and bounces it elastically off the cube faces.
pub fn movement_system(world: &mut World, dt: f32) {
    for (position, velocity) in world.query_mut::<(&mut Position, &mut Velocity)>() {
        position.0 += velocity.0 * dt;
        for axis in 0..3 {
            if position.0[axis] > HALF_EXTENT {
                position.0[axis] = HALF_EXTENT;
                velocity.0[axis] = -velocity.0[axis];
            } else if position.0[axis] < -HALF_EXTENT {
                position.0[axis] = -HALF_EXTENT;
                velocity.0[axis] = -velocity.0[axis];
            }
        }
    }
}

/// Fixed-step accumulator: turns elapsed frame time into a number of steps.
#[derive(Default)]
pub struct Accumulator {
    accumulated: f32,
}

impl Accumulator {
    /// Adds `frame_seconds` and returns how many fixed steps to run now (at most
    /// `MAX_STEPS_PER_FRAME`). Time beyond that cap is dropped.
    pub fn advance(&mut self, frame_seconds: f32) -> u32 {
        self.accumulated += frame_seconds.max(0.0);
        let mut steps = 0;
        while self.accumulated >= DT && steps < MAX_STEPS_PER_FRAME {
            self.accumulated -= DT;
            steps += 1;
        }
        if steps == MAX_STEPS_PER_FRAME && self.accumulated >= DT {
            self.accumulated = 0.0;
        }
        steps
    }
}

/// FNV-1a 64-bit (offset 0xcbf29ce484222325, prime 0x100000001b3).
pub(crate) struct Fnv1a64(u64);

impl Fnv1a64 {
    pub(crate) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub(crate) fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prng_known_values() {
        // Reference values computed independently (Python big-integer arithmetic).
        let mut rng = XorShift64Star::new(SEED);
        let first: Vec<u64> = (0..3).map(|_| rng.next_u64()).collect();
        assert_eq!(first, PRNG_FIRST_THREE);
    }

    #[test]
    fn prng_f32_in_unit_range() {
        let mut rng = XorShift64Star::new(SEED);
        for _ in 0..100_000 {
            let v = rng.next_f32();
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn fnv1a_empty_and_known() {
        let mut h = Fnv1a64::new();
        assert_eq!(h.finish(), 0xcbf2_9ce4_8422_2325);
        h.write(b"a");
        assert_eq!(h.finish(), 0xaf63_dc4c_8601_ec8c);
    }

    fn single(position: Vec3, velocity: Vec3) -> World {
        let mut world = World::new();
        world.spawn((Position(position), Velocity(velocity)));
        world
    }

    fn read(world: &mut World) -> (Vec3, Vec3) {
        world
            .query_mut::<(&Position, &Velocity)>()
            .into_iter()
            .map(|(p, v)| (p.0, v.0))
            .next()
            .expect("one entity")
    }

    #[test]
    fn bounces_off_positive_face() {
        let mut world = single(Vec3::new(49.99, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0));
        movement_system(&mut world, DT);
        let (p, v) = read(&mut world);
        assert_eq!(p.x, HALF_EXTENT);
        assert_eq!(v.x, -3.0);
    }

    #[test]
    fn bounces_off_negative_face_each_axis() {
        let mut world = single(Vec3::splat(-49.99), Vec3::splat(-3.0));
        movement_system(&mut world, DT);
        let (p, v) = read(&mut world);
        assert_eq!(p, Vec3::splat(-HALF_EXTENT));
        assert_eq!(v, Vec3::splat(3.0));
    }

    #[test]
    fn no_bounce_inside() {
        let mut world = single(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0));
        movement_system(&mut world, DT);
        let (p, v) = read(&mut world);
        assert_eq!(p, Vec3::new(1.0, 2.0, 3.0) * DT);
        assert_eq!(v, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn initial_state_in_ranges() {
        let mut sim = Simulation::new(1000);
        for (p, v, s, t) in sim
            .world
            .query_mut::<(&Position, &Velocity, &Scale, &Tint)>()
        {
            assert!(p.0.abs().max_element() <= HALF_EXTENT);
            assert!(v.0.abs().max_element() <= 5.0);
            assert!((0.5..1.5).contains(&s.0));
            assert!(t.0.min_element() >= 0.3 && t.0.max_element() < 1.0);
        }
    }

    #[test]
    fn accumulator_caps_and_drops() {
        let mut acc = Accumulator::default();
        assert_eq!(acc.advance(DT * 0.5), 0);
        assert_eq!(acc.advance(DT * 0.6), 1);
        assert_eq!(acc.advance(1.0), MAX_STEPS_PER_FRAME);
        // Excess was dropped, so a tiny frame runs no steps.
        assert_eq!(acc.advance(0.0), 0);
    }

    fn run(entities: u32, ticks: u64) -> u64 {
        let mut sim = Simulation::new(entities);
        for _ in 0..ticks {
            sim.step();
        }
        sim.state_hash()
    }

    #[test]
    fn determinism_same_hash_twice() {
        assert_eq!(run(10_000, 100), run(10_000, 100));
    }

    /// Regression value recorded on Linux (x86_64), not a cross-platform reference.
    #[test]
    fn hash_1000_ticks_10000_entities_linux_regression() {
        assert_eq!(run(10_000, 1000), HASH_1000_TICKS_10000_ENTITIES);
    }

    /// Regression value recorded on Linux (x86_64), not a cross-platform reference.
    #[test]
    fn hash_1000_ticks_100_entities_linux_regression() {
        assert_eq!(run(100, 1000), HASH_1000_TICKS_100_ENTITIES);
    }

    const PRNG_FIRST_THREE: [u64; 3] = [
        0x9857_fb32_c9ef_b5e4,
        0xc0ce_ba4b_4a71_bce4,
        0x1399_ce5b_8adb_52c4,
    ];
    const HASH_1000_TICKS_10000_ENTITIES: u64 = 0xd3a9_a58b_38f4_fb59;
    const HASH_1000_TICKS_100_ENTITIES: u64 = 0x3f40_61a4_62b6_3289;
}
