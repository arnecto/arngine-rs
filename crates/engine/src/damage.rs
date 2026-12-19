//! Zone-based permanent deformation (spec section 3.12, step 3): how stiff each zone is,
//! and how a dent moves points. Pure geometry and numbers; `car` feeds it with contact
//! impulses. The tunable damage values are data (`car_params`); the shape of the folds is
//! here. Car frame: +x forward, +y up, +z right.

use glam::Vec3;

use crate::car_body::Section;
use crate::car_params::{DriveDamageParams, ZoneParams, ZoneSet};
use crate::vehicle::{FRONT_AXLE_X, REAR_AXLE_X};

/// The box that never deforms, as minimum and maximum corner.
pub const CORE_MIN: Vec3 = Vec3::new(-0.9, -0.2, -0.55);
pub const CORE_MAX: Vec3 = Vec3::new(0.9, 0.25, 0.55);

/// Sideways crumpling of a dented point, relative to how far it was pushed in: regular
/// folds across the impact direction and a smaller irregular part.
const FOLD: f32 = 0.11;
const FOLD_LENGTH: f32 = 0.55;
const WRINKLE: f32 = 0.035;
/// Size of the irregularities (m). The wrinkles vary smoothly in between, so that points a
/// few millimetres apart do not cross each other on a finely divided body.
const WRINKLE_CELL: f32 = 0.15;

/// The name and values of the zone that takes a hit on a part of `section` pushing along `direction` (car frame,
/// from the car into the obstacle), and the depth it can still give. `used` is the depth
/// the part has already given in that direction.
pub fn zone_for(
    zones: &ZoneSet,
    section: Section,
    direction: Vec3,
    used: f32,
) -> (&'static str, ZoneParams, f32) {
    let along_car = direction.x.abs() >= direction.y.abs().max(direction.z.abs());
    let end = matches!(
        (section, direction.x > 0.0),
        (Section::Front, true) | (Section::Rear, false)
    );
    let ZoneSet {
        crumple,
        panel,
        core,
        ..
    } = *zones;
    if !along_car {
        ("panel", panel, (panel.max_depth_m - used).max(0.0))
    } else if end && used < crumple.max_depth_m {
        ("crumple", crumple, crumple.max_depth_m - used)
    } else {
        let limit = if end { crumple.max_depth_m } else { 0.0 } + core.max_depth_m;
        ("core", core, (limit - used).max(0.0))
    }
}

/// How far the core box reaches along `direction`.
fn core_support(direction: Vec3) -> f32 {
    (direction * CORE_MIN)
        .max(direction * CORE_MAX)
        .element_sum()
}

/// One step's worth of crushing by one obstacle.
#[derive(Clone, Copy, Debug)]
pub struct Dent {
    /// Unit vector from the car into the obstacle; points are pushed against it.
    direction: Vec3,
    tangents: [Vec3; 2],
    /// Bounds of the contact area along the tangents.
    low: [f32; 2],
    high: [f32; 2],
    /// Position of the contact along `direction`.
    face: f32,
    depth: f32,
    radius: f32,
}

impl Dent {
    /// `contacts` are the contact points on the car, in its frame; `direction` is a unit
    /// vector.
    pub fn new(direction: Vec3, contacts: &[Vec3], depth: f32, radius: f32) -> Self {
        let (first, second) = direction.any_orthonormal_pair();
        // Prefer tangents along the car's axes, so the contact area is a tight box.
        let tangents = if direction.x.abs() > 0.7 {
            let z = direction.cross(Vec3::Y).normalize_or(second);
            [z.cross(direction), z]
        } else {
            let x = (Vec3::X - direction * direction.x).normalize_or(first);
            [x, direction.cross(x)]
        };
        let mut dent = Self {
            direction,
            tangents,
            low: [f32::MAX; 2],
            high: [f32::MIN; 2],
            face: f32::MIN,
            depth,
            radius,
        };
        for &point in contacts {
            for (axis, tangent) in tangents.iter().enumerate() {
                let value = point.dot(*tangent);
                dent.low[axis] = dent.low[axis].min(value);
                dent.high[axis] = dent.high[axis].max(value);
            }
            dent.face = dent.face.max(point.dot(direction));
        }
        dent
    }

    /// How far a point at `p` is pushed in. The material between the core and the contact
    /// is compressed evenly, so points keep their order and never turn inside out; the
    /// core does not move.
    fn amount(&self, p: Vec3) -> f32 {
        let core = core_support(self.direction);
        let behind = p.dot(self.direction) - core;
        if behind <= 0.0 {
            return 0.0;
        }
        let length = (self.face - core).max(self.depth / 0.9);
        let along = (behind / length).min(1.0);
        let mut outside = 0.0;
        for (axis, tangent) in self.tangents.iter().enumerate() {
            let value = p.dot(*tangent);
            let gap = (self.low[axis] - value)
                .max(value - self.high[axis])
                .max(0.0);
            outside += gap * gap;
        }
        let t = (1.0 - outside.sqrt() / self.radius).clamp(0.0, 1.0);
        let falloff = t * t * (3.0 - 2.0 * t);
        (self.depth * along * falloff).min(behind * 0.95)
    }

    /// New position of a collision hull point.
    pub fn push(&self, p: Vec3) -> Vec3 {
        p - self.direction * self.amount(p)
    }

    /// New position of a visible point: pushed in and crumpled a little. `rest` (the
    /// undamaged position) selects the wrinkle, so it is the same every time.
    pub fn crumple(&self, p: Vec3, rest: Vec3) -> Vec3 {
        let amount = self.amount(p);
        if amount == 0.0 {
            return p;
        }
        let [a, b] = self.tangents;
        let phase =
            rest.dot(self.direction) * (std::f32::consts::TAU / FOLD_LENGTH) + rest.dot(b) * 3.0;
        // A triangle wave rather than a sine, whose last bits depend on the maths library.
        let turns = phase / std::f32::consts::TAU;
        let fold = 4.0 * (turns - turns.floor() - 0.5).abs() - 1.0;
        let wrinkle = a * (smooth_noise(rest, 17.3) * WRINKLE + fold * FOLD)
            + b * (smooth_noise(rest, 41.9) * WRINKLE);
        p - self.direction * amount + wrinkle * amount
    }
}

/// How far from the centre line a mounting is measured: a little outside the wheel's middle.
const MOUNT_Z: f32 = 0.8;
/// Where crash damage to each wheel's mounting is measured, in the car frame, in the wheel
/// order of `vehicle` (front left, front right, rear left, rear right).
const WHEEL_MOUNTS: [Vec3; 4] = [
    Vec3::new(FRONT_AXLE_X, -0.25, -MOUNT_Z),
    Vec3::new(FRONT_AXLE_X, -0.25, MOUNT_Z),
    Vec3::new(REAR_AXLE_X, -0.25, -MOUNT_Z),
    Vec3::new(REAR_AXLE_X, -0.25, MOUNT_Z),
];
/// The crash damage that affects driving.
#[derive(Clone, Debug)]
pub struct DriveDamage {
    /// The wheel mountings, moved by the dents.
    mounts: [Vec3; 4],
    /// Share of the engine force that is left.
    pub power: f32,
}

impl Default for DriveDamage {
    fn default() -> Self {
        Self {
            mounts: WHEEL_MOUNTS,
            power: 1.0,
        }
    }
}

impl DriveDamage {
    /// Moves the wheel mountings with a dent.
    pub fn hit(&mut self, dent: &Dent) {
        for mount in &mut self.mounts {
            *mount = dent.push(*mount);
        }
    }

    /// Lowers the engine power for a front end pushed in by `depth` metres.
    pub fn front_crushed(&mut self, depth: f32, params: &DriveDamageParams) {
        let (start, full) = (params.engine_damage_start_m, params.engine_damage_full_m);
        let damage = ((depth - start) / (full - start)).clamp(0.0, 1.0);
        self.power = self
            .power
            .min(1.0 - (1.0 - params.lowest_engine_power) * damage);
    }

    /// How far each wheel is bent, from 0 to 1.
    fn bend(&self, params: &DriveDamageParams) -> [f32; 4] {
        let (start, full) = (params.wheel_bend_start_m, params.wheel_bend_full_m);
        std::array::from_fn(|i| {
            let moved = self.mounts[i].distance(WHEEL_MOUNTS[i]);
            ((moved - start) / (full - start)).clamp(0.0, 1.0)
        })
    }

    /// Angle added to each wheel's steering; positive is to the left. It makes the car pull
    /// towards the damaged side (a rear wheel steers the opposite way for that).
    pub fn toe(&self, params: &DriveDamageParams) -> [f32; 4] {
        let bend = self.bend(params);
        std::array::from_fn(|i| {
            let left = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            let front = if i < 2 { 1.0 } else { -1.0 };
            if bend[i] > 0.0 {
                left * front * params.max_toe_rad * bend[i]
            } else {
                0.0
            }
        })
    }

    /// Lean of each wheel about the car's forward axis, top inwards.
    pub fn camber(&self, params: &DriveDamageParams) -> [f32; 4] {
        let bend = self.bend(params);
        std::array::from_fn(|i| {
            let left = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            left * params.max_camber_rad * bend[i]
        })
    }

    /// The values that describe this damage, for the hash.
    pub fn state(&self) -> impl Iterator<Item = f32> + '_ {
        self.mounts
            .iter()
            .flat_map(|m| m.to_array())
            .chain([self.power])
    }
}

/// `noise` at the corners of a lattice of `WRINKLE_CELL`, interpolated between them.
fn smooth_noise(p: Vec3, seed: f32) -> f32 {
    let scaled = p / WRINKLE_CELL;
    let base = scaled.floor();
    let t = scaled - base;
    let mut sum = 0.0;
    for corner in 0..8_u8 {
        let offset = Vec3::new(
            f32::from(corner & 1),
            f32::from((corner >> 1) & 1),
            f32::from(corner >> 2),
        );
        // Also turns a negative zero into a positive one, which hashes differently.
        let weight = Vec3::ONE - t + offset * (2.0 * t - Vec3::ONE);
        sum += noise(base + offset, seed) * weight.x * weight.y * weight.z;
    }
    sum
}

/// A repeatable value in -1..1 for a position, made with integer arithmetic only.
fn noise(p: Vec3, seed: f32) -> f32 {
    let mut hash = seed.to_bits();
    for value in p.to_array() {
        hash = (hash ^ value.to_bits()).wrapping_mul(0x9E37_79B1);
        hash ^= hash >> 15;
    }
    (hash >> 16) as f32 / 32_767.5 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_params::CarParams;

    fn front_dent(depth: f32) -> Dent {
        let contacts = [Vec3::new(2.25, -0.3, -0.8), Vec3::new(2.25, 0.0, 0.8)];
        let radius = CarParams::default().damage_zones.crumple.radius_m;
        Dent::new(Vec3::X, &contacts, depth, radius)
    }

    #[test]
    fn the_face_moves_by_the_depth_and_the_core_stays() {
        let dent = front_dent(0.5);
        let face = Vec3::new(2.25, -0.1, 0.0);
        assert!((dent.push(face).x - 1.75).abs() < 1e-5);
        for p in [Vec3::new(0.9, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.9)] {
            assert_eq!(dent.push(p), p);
            assert_eq!(dent.crumple(p, p), p);
        }
    }

    #[test]
    fn points_keep_their_order_even_when_dented_repeatedly() {
        let mut xs: Vec<f32> = (0..=20).map(|i| 0.9 + 1.35 * i as f32 / 20.0).collect();
        for _ in 0..30 {
            let dent = front_dent(0.4);
            for x in &mut xs {
                *x = dent.push(Vec3::new(*x, 0.0, 0.0)).x;
            }
            assert!(xs.windows(2).all(|pair| pair[1] >= pair[0]), "{xs:?}");
            assert!(xs.iter().all(|&x| x >= 0.9 - 1e-6), "{xs:?}");
        }
    }

    #[test]
    fn the_dent_fades_out_beside_the_contact() {
        let contacts = [Vec3::new(2.25, 0.0, -0.1), Vec3::new(2.25, 0.0, 0.1)];
        let dent = Dent::new(Vec3::X, &contacts, 0.3, 0.4);
        let at = |z: f32| 2.25 - dent.push(Vec3::new(2.25, 0.0, z)).x;
        assert!((at(0.0) - 0.3).abs() < 1e-5);
        assert!(at(0.3) > 0.05 && at(0.3) < 0.25);
        assert_eq!(at(0.6), 0.0);
    }

    #[test]
    fn zones_depend_on_place_and_direction() {
        let zones = CarParams::default().damage_zones;
        let zone = |section, direction, used| zone_for(&zones, section, direction, used);
        assert_eq!(zone(Section::Front, Vec3::X, 0.0).0, "crumple");
        assert_eq!(zone(Section::Rear, Vec3::NEG_X, 0.0).0, "crumple");
        assert_eq!(zone(Section::Cabin, Vec3::X, 0.0).0, "core");
        assert_eq!(zone(Section::Front, Vec3::Z, 0.0).0, "panel");
        assert_eq!(zone(Section::Front, Vec3::X, 0.72).0, "core");
        assert_eq!(zone(Section::Front, Vec3::X, 1.0).2, 0.0);
    }
}
