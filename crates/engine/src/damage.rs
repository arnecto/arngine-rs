//! Zone-based permanent deformation (spec section 3.12, step 3): how stiff each zone is,
//! and how a dent moves points. Pure geometry and numbers; `car` feeds it with contact
//! impulses. All tunable damage values are the constants below. Car frame: +x forward,
//! +y up, +z right.

use glam::Vec3;

use crate::car_body::Section;

/// How one kind of structure gives way.
#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub name: &'static str,
    /// Contact impulse of one step (N s) up to which the structure holds. Divided by the
    /// step length it is the crushing force.
    pub threshold: f32,
    /// Share of the impulse above the threshold that the structure does not pass on: the
    /// car keeps that momentum and moves on into the obstacle.
    pub softness: f32,
    /// Width in metres of the smooth transition around the contact area.
    pub radius: f32,
    /// Largest depth in metres that this zone adds.
    pub max_depth: f32,
}

/// Front and rear ends.
pub const CRUMPLE: Zone = Zone {
    name: "crumple",
    threshold: 4200.0,
    softness: 1.0,
    radius: 0.45,
    max_depth: 0.72,
};
/// Doors, roof, bonnet and fender skin.
pub const PANEL: Zone = Zone {
    name: "panel",
    threshold: 3000.0,
    softness: 0.9,
    radius: 0.55,
    max_depth: 0.26,
};
/// Passenger cell, engine block and frame rails; also what is left of an end once its
/// crumple zone is used up.
pub const CORE: Zone = Zone {
    name: "core",
    threshold: 14_000.0,
    softness: 0.5,
    radius: 0.35,
    max_depth: 0.1,
};

/// The box that never deforms, as minimum and maximum corner.
pub const CORE_MIN: Vec3 = Vec3::new(-0.9, -0.2, -0.55);
pub const CORE_MAX: Vec3 = Vec3::new(0.9, 0.25, 0.55);

/// Sideways crumpling of a dented point, relative to how far it was pushed in: regular
/// folds across the impact direction and a smaller irregular part.
const FOLD: f32 = 0.11;
const FOLD_LENGTH: f32 = 0.55;
const WRINKLE: f32 = 0.035;

/// The zone that takes a hit on a part of `section` pushing along `direction` (car frame,
/// from the car into the obstacle), and the depth it can still give. `used` is the depth
/// the part has already given in that direction.
pub fn zone_for(section: Section, direction: Vec3, used: f32) -> (Zone, f32) {
    let along_car = direction.x.abs() >= direction.y.abs().max(direction.z.abs());
    let end = matches!(
        (section, direction.x > 0.0),
        (Section::Front, true) | (Section::Rear, false)
    );
    if !along_car {
        (PANEL, (PANEL.max_depth - used).max(0.0))
    } else if end && used < CRUMPLE.max_depth {
        (CRUMPLE, CRUMPLE.max_depth - used)
    } else {
        let limit = if end { CRUMPLE.max_depth } else { 0.0 } + CORE.max_depth;
        (CORE, (limit - used).max(0.0))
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
        let wrinkle =
            a * (noise(rest, 17.3) * WRINKLE + fold * FOLD) + b * (noise(rest, 41.9) * WRINKLE);
        p - self.direction * amount + wrinkle * amount
    }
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

    fn front_dent(depth: f32) -> Dent {
        let contacts = [Vec3::new(2.25, -0.3, -0.8), Vec3::new(2.25, 0.0, 0.8)];
        Dent::new(Vec3::X, &contacts, depth, CRUMPLE.radius)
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
        assert_eq!(zone_for(Section::Front, Vec3::X, 0.0).0.name, "crumple");
        assert_eq!(zone_for(Section::Rear, Vec3::NEG_X, 0.0).0.name, "crumple");
        assert_eq!(zone_for(Section::Cabin, Vec3::X, 0.0).0.name, "core");
        assert_eq!(zone_for(Section::Front, Vec3::Z, 0.0).0.name, "panel");
        assert_eq!(zone_for(Section::Front, Vec3::X, 0.72).0.name, "core");
        assert_eq!(zone_for(Section::Front, Vec3::X, 1.0).1, 0.0);
    }
}
