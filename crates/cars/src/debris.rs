//! Crash debris (spec section 3.12): shards, chips of paint and plastic and sparks, as a
//! small particle system of its own. It only looks: nothing here touches the car, the
//! physics world or the hashes. Randomness comes from a seeded generator, so the same
//! run gives the same pieces. No window or GPU dependency.

use glam::{Quat, Vec3};

use engine::module::base::{GRAVITY, Pose};

/// The most pieces the data file may ask for.
pub const MAX_PIECES: u32 = 8192;
/// Sparks have their own small pool, so that they never push out the pieces.
pub const MAX_SPARKS: usize = 256;

/// Share of the speed into a surface that a piece keeps when it bounces off.
const BOUNCE: f32 = 0.3;
/// Share of the speed along the ground that a bounce leaves.
const SLIDE: f32 = 0.65;
/// A piece that bounces off the ground slower than this (m/s) stays down.
const SETTLE_SPEED: f32 = 0.7;
/// Height of settled pieces above the ground, to stay clear of its surface.
const LIE_HEIGHT: f32 = 0.004;
/// Seed of the generator after every reset.
const SEED: u64 = 0x5eed_c4a5_4d3b_2157;

/// What a piece is made of; the renderer picks the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Paint,
    Plastic,
    Glass,
    Headlight,
    TailLamp,
    Spark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub rotation: Quat,
    /// Angular velocity in rad/s.
    spin: Vec3,
    /// Scale of the unit shard along its own axes, in metres.
    pub size: Vec3,
    pub material: Material,
    /// Seconds left; infinite for pieces.
    pub life: f32,
    pub resting: bool,
}

/// SplitMix64.
#[derive(Clone)]
pub struct Rng(pub(crate) u64);

impl Rng {
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    /// Uniform in the cube from -1 to 1.
    pub fn cube(&mut self) -> Vec3 {
        Vec3::new(
            self.range(-1.0, 1.0),
            self.range(-1.0, 1.0),
            self.range(-1.0, 1.0),
        )
    }
}

/// A fixed number of places; when all are taken, the oldest is used again.
struct Ring {
    items: Vec<Particle>,
    capacity: usize,
    next: usize,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
            capacity,
            next: 0,
        }
    }

    fn push(&mut self, particle: Particle) {
        if self.capacity == 0 {
            return;
        }
        if self.items.len() < self.capacity {
            self.items.push(particle);
        } else {
            self.items[self.next] = particle;
        }
        self.next = (self.next + 1) % self.capacity;
    }
}

/// All loose pieces of one scene.
pub struct Debris {
    pieces: Ring,
    sparks: Ring,
    pub rng: Rng,
}

impl Debris {
    pub fn new(max_pieces: u32) -> Self {
        Self {
            pieces: Ring::new(max_pieces.min(MAX_PIECES) as usize),
            sparks: Ring::new(MAX_SPARKS),
            rng: Rng(SEED),
        }
    }

    /// Changes the largest number of pieces; the ones beyond it vanish.
    pub fn set_capacity(&mut self, max_pieces: u32) {
        let capacity = max_pieces.min(MAX_PIECES) as usize;
        if capacity == self.pieces.capacity {
            return;
        }
        self.pieces.items.truncate(capacity);
        self.pieces
            .items
            .reserve_exact(capacity - self.pieces.items.len());
        self.pieces.capacity = capacity;
        self.pieces.next = if self.pieces.items.len() < capacity {
            self.pieces.items.len()
        } else {
            0
        };
    }

    pub fn pieces(&self) -> &[Particle] {
        &self.pieces.items
    }

    /// Sparks, including burnt-out ones (`life` not above zero).
    pub fn sparks(&self) -> &[Particle] {
        &self.sparks.items
    }

    /// Throws off one piece about `size` metres across.
    pub fn throw(&mut self, material: Material, position: Vec3, velocity: Vec3, size: f32) {
        let rng = &mut self.rng;
        let turn = rng.cube();
        let spin = rng.cube() * 14.0;
        let size = Vec3::new(size * rng.range(0.6, 1.4), 1.0, size * rng.range(0.5, 1.2));
        self.pieces.push(Particle {
            position,
            velocity,
            rotation: Quat::from_scaled_axis(turn * 3.0),
            spin,
            size,
            material,
            life: f32::INFINITY,
            resting: false,
        });
    }

    pub fn spark(&mut self, position: Vec3, velocity: Vec3) {
        let life = self.rng.range(0.15, 0.55);
        self.sparks.push(Particle {
            position,
            velocity,
            rotation: Quat::IDENTITY,
            spin: Vec3::ZERO,
            size: Vec3::new(0.02, 1.0, 0.008),
            material: Material::Spark,
            life,
            resting: false,
        });
    }

    /// Moves everything by `dt` seconds over the flat ground, off the boxes given as pose
    /// and half extents.
    pub fn step(&mut self, dt: f32, boxes: &[(Pose, Vec3)]) {
        for piece in &mut self.pieces.items {
            if !piece.resting {
                fly(piece, dt, boxes);
            }
        }
        for spark in &mut self.sparks.items {
            if spark.life <= 0.0 {
                continue;
            }
            spark.life -= dt;
            fly(spark, dt, boxes);
            // A streak along its path.
            if let Some(direction) = spark.velocity.try_normalize() {
                spark.rotation = Quat::from_rotation_arc(Vec3::X, direction);
                spark.size.x = (spark.velocity.length() * 0.012).clamp(0.02, 0.18);
            }
        }
    }
}

fn fly(p: &mut Particle, dt: f32, boxes: &[(Pose, Vec3)]) {
    p.velocity.y -= GRAVITY * dt;
    // Air drag, which small flat pieces feel clearly.
    p.velocity *= 1.0 - 0.3 * dt;
    p.position += p.velocity * dt;
    if p.spin != Vec3::ZERO {
        p.rotation = (Quat::from_scaled_axis(p.spin * dt) * p.rotation).normalize();
    }
    for &(pose, half) in boxes {
        let local = pose.rotation.inverse() * (p.position - pose.position);
        let inside = half - local.abs();
        if inside.min_element() <= 0.0 {
            continue;
        }
        // Out through the nearest face.
        let axis = if inside.x <= inside.y.min(inside.z) {
            0
        } else if inside.y <= inside.z {
            1
        } else {
            2
        };
        let mut normal = Vec3::ZERO;
        normal[axis] = if local[axis] < 0.0 { -1.0 } else { 1.0 };
        let normal = pose.rotation * normal;
        p.position += normal * inside[axis];
        let into = p.velocity.dot(normal);
        if into < 0.0 {
            p.velocity -= normal * into * (1.0 + BOUNCE);
        }
    }
    if p.position.y > LIE_HEIGHT {
        return;
    }
    p.position.y = LIE_HEIGHT;
    if p.velocity.y < 0.0 {
        p.velocity.y *= -BOUNCE;
        p.velocity.x *= SLIDE;
        p.velocity.z *= SLIDE;
        p.spin *= SLIDE;
    }
    if p.velocity.y < SETTLE_SPEED && p.velocity.x.hypot(p.velocity.z) < SETTLE_SPEED {
        // Lies flat, keeping its heading.
        let along = p.rotation * Vec3::X;
        p.rotation = Quat::from_rotation_y(f32::atan2(-along.z, along.x));
        p.velocity = Vec3::ZERO;
        p.resting = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_pieces_are_used_again_at_the_limit() {
        let mut debris = Debris::new(10);
        for i in 0..25 {
            debris.throw(Material::Glass, Vec3::Y * i as f32, Vec3::ZERO, 0.02);
        }
        assert_eq!(debris.pieces().len(), 10);
        assert!(debris.pieces().iter().all(|p| p.position.y >= 15.0));
        for _ in 0..1000 {
            debris.spark(Vec3::Y, Vec3::X);
        }
        assert_eq!(debris.sparks().len(), MAX_SPARKS);
        debris.set_capacity(4);
        assert_eq!(debris.pieces().len(), 4);
        debris.set_capacity(20);
        for _ in 0..50 {
            debris.throw(Material::Paint, Vec3::Y, Vec3::ZERO, 0.02);
        }
        assert_eq!(debris.pieces().len(), 20);
    }

    #[test]
    fn pieces_fall_bounce_and_settle_and_stay_out_of_boxes() {
        let wall = (
            Pose {
                position: Vec3::new(-0.5, 1.5, 0.0),
                rotation: Quat::IDENTITY,
            },
            Vec3::new(0.5, 1.5, 8.0),
        );
        let mut debris = Debris::new(100);
        for _ in 0..100 {
            let velocity = debris.rng.cube() * 3.0 - Vec3::X * 15.0;
            debris.throw(Material::Glass, Vec3::new(1.0, 1.0, 0.0), velocity, 0.02);
        }
        for _ in 0..600 {
            debris.step(1.0 / 60.0, &[wall]);
        }
        for p in debris.pieces() {
            assert!(p.resting, "{p:?}");
            assert!(p.position.x > -0.01, "through the wall: {}", p.position);
            assert!((p.position.y - LIE_HEIGHT).abs() < 1e-6);
        }
    }
}
