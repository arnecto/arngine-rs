//! Whole-body bending (spec section 3.12, option B of `docs/RESEARCH_DEFORMATION.md`): a
//! coarse lattice over the car's undamaged bounding box whose nodes keep a permanent
//! displacement, so that a hit on a narrow obstacle bends the silhouette, sill and roof.
//! It is not a node-beam model: no masses, velocities or time; it changes only on a
//! crushing step. So far it moves only what is drawn (and it is part of the state hash).
//! Only exact arithmetic (+ - * / and square roots), so it is deterministic.
//! Car frame: +x forward, +y up, +z right.
//!
//! The contact region stays where it is, and the rest of the car moves on towards the
//! obstacle: with a hit on a side the ends (a banana in plan view), with a hit on an end
//! the corners of that end. An obstacle as wide as the car leaves nothing to move.

use glam::Vec3;

use crate::car::CAR_REST_HEIGHT;
use crate::damage::ObstacleShape;
use crate::vehicle::{FRONT_AXLE_X, REAR_AXLE_X, WHEEL_RADIUS, WHEEL_Z};

/// Nodes along x, y and z.
const NX: usize = 9;
const NY: usize = 4;
const NZ: usize = 5;
const NODES: usize = NX * NY * NZ;

/// The impact speed (m/s, 50 km/h) up to which the bend follows the dent depth alone; a
/// faster step bends more in proportion, at most this many times. (The dents of a very
/// fast hit are no deeper: the zones give only so much.)
const FULL_SPEED_MPS: f32 = 50.0 / 3.6;
const MAX_SPEED_FACTOR: f32 = 1.5;
/// Hit on a side: how far the ends move per metre of dent depth, and the distance along
/// the car from the obstacle's outline (m) at which they move that far. In between they
/// follow the distance to the power of 1.5, which curves the car.
const SIDE_GAIN: f32 = 1.4;
const SIDE_REACH_M: f32 = 1.85;
/// A hit nearer to an end than this (m) bends the car less, in proportion.
const SIDE_ARM_M: f32 = 1.5;
/// Hit on a side: how far the roof above the hit sinks and is drawn inwards, per metre of
/// dent depth; it fades out this far along the car from the obstacle (m).
const SAG_DOWN: f32 = 0.45;
const SAG_IN: f32 = 0.08;
const SAG_REACH_M: f32 = 1.0;
/// The share of the sag taken by each layer of nodes, from the sill up to the roof.
const SAG_LAYER: [f32; NY] = [0.0, 0.0, 0.35, 1.0];
/// Hit on an end: how far the corners move on and in towards the obstacle per metre of
/// dent depth, the distance beside the obstacle's outline (m) at which they move that
/// far, and the distance from the middle of the car (m) where the bending begins.
const END_GAIN: f32 = 0.58;
const END_IN: f32 = 0.34;
const END_REACH_M: f32 = 0.45;
const END_START_M: f32 = 0.6;
/// Stiffness of a link between neighbouring nodes against the pull of a node towards its
/// own target, and the fixed number of relaxation sweeps.
const LINK: f32 = 0.35;
const SWEEPS: usize = 24;
/// The places round a wheel arch whose mean movement the wheel takes: along the car and
/// up from the wheel's centre, and out from the middle of the car (m).
const ARCH: [[f32; 2]; 5] = [
    [-0.4, 0.0],
    [-0.28, 0.28],
    [0.0, 0.4],
    [0.28, 0.28],
    [0.4, 0.0],
];
const ARCH_Z_M: f32 = 0.85;
/// The running gear moves with the body inside this distance from the middle line (m),
/// with its wheel outside the second one, and in between from one to the other.
const GEAR_BODY_Z_M: f32 = 0.25;
const GEAR_WHEEL_Z_M: f32 = 0.6;
/// The most a node is ever moved (m).
const MAX_OFFSET_M: f32 = 0.55;

fn index(i: usize, j: usize, k: usize) -> usize {
    (i * NY + j) * NZ + k
}

/// 0 up to 0, 1 from 1 on, smooth in between.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The lattice of one car.
pub struct Lattice {
    min: Vec3,
    size: Vec3,
    /// Permanent displacement of each node.
    nodes: [Vec3; NODES],
    /// Counts the hits that bent it; 0 is straight.
    version: u64,
    /// Keeps it straight, to compare a run with one without bending.
    #[cfg(test)]
    pub off: bool,
}

impl Lattice {
    /// Over the bounding box of the undamaged body points `rest`.
    pub fn new(rest: &[Vec3]) -> Self {
        let (min, max) = rest.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(min, max), &p| (min.min(p), max.max(p)),
        );
        Self {
            min,
            size: (max - min).max(Vec3::splat(0.1)),
            nodes: [Vec3::ZERO; NODES],
            version: 0,
            #[cfg(test)]
            off: false,
        }
    }

    /// 0 while straight; grows with every hit that bends it.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Bends the car for one crushing step of `depth` metres along the unit vector
    /// `direction` (from the car into the obstacle) against `obstacle`, both in the car
    /// frame, closing on it at `speed` m/s.
    pub fn hit(&mut self, direction: Vec3, depth: f32, speed: f32, obstacle: &ObstacleShape) {
        let depth = depth * (speed / FULL_SPEED_MPS).clamp(1.0, MAX_SPEED_FACTOR);
        #[cfg(test)]
        if self.off {
            return;
        }
        // A hit from above or below bends nothing; diagonal ones are shared.
        let (end, side) = (direction.x * direction.x, direction.z * direction.z);
        let (sx, sz) = (1.0_f32.copysign(direction.x), 1.0_f32.copysign(direction.z));
        let (low_x, high_x) = obstacle.span(Vec3::X);
        let (low_z, high_z) = obstacle.span(Vec3::Z);
        let max = self.min + self.size;
        let middle_x = (0.5 * (low_x + high_x)).clamp(self.min.x, max.x);
        let central = ((middle_x - self.min.x).min(max.x - middle_x) / SIDE_ARM_M).min(1.0);
        let middle_z = 0.5 * (low_z + high_z);
        let nose = if sx > 0.0 { max.x } else { -self.min.x };
        let step = self.size / Vec3::new((NX - 1) as f32, (NY - 1) as f32, (NZ - 1) as f32);

        let mut target = [Vec3::ZERO; NODES];
        let mut pinned = [false; NODES];
        let mut moves = false;
        for i in 0..NX {
            for (j, &layer) in SAG_LAYER.iter().enumerate() {
                for k in 0..NZ {
                    let at = self.min + step * Vec3::new(i as f32, j as f32, k as f32);
                    let beside_x = (low_x - at.x).max(at.x - high_x).max(0.0);
                    let beside_z = (low_z - at.z).max(at.z - high_z).max(0.0);
                    let along = smooth((sx * at.x - END_START_M) / (nose - END_START_M).max(0.1));

                    let reach = (beside_x / SIDE_REACH_M).min(1.0);
                    let ends = reach * reach.sqrt() * central;
                    let sag = layer * (1.0 - smooth(beside_x / SAG_REACH_M)) * central;
                    let from_side =
                        Vec3::new(0.0, -SAG_DOWN * sag, sz * (SIDE_GAIN * ends - SAG_IN * sag));
                    let corner = (beside_z / END_REACH_M).min(1.0) * along;
                    let inwards = if at.z > middle_z { -1.0 } else { 1.0 };
                    let from_end = Vec3::new(sx * END_GAIN, 0.0, inwards * END_IN) * corner;

                    let node = index(i, j, k);
                    target[node] = (from_side * side + from_end * end) * depth;
                    moves |= target[node] != Vec3::ZERO;
                    // The contact region and what an end hit does not reach stay.
                    pinned[node] = (side < 0.25 || beside_x == 0.0)
                        && (end < 0.25 || beside_z == 0.0 || along == 0.0);
                }
            }
        }
        if !moves {
            return;
        }
        for (node, step) in self.nodes.iter_mut().zip(relax(&target, &pinned)) {
            let bent = *node + step;
            let length = bent.length();
            *node = if length > MAX_OFFSET_M {
                bent * (MAX_OFFSET_M / length)
            } else {
                bent
            };
        }
        self.version += 1;
    }

    /// How far the body at the undamaged position `rest` is moved.
    pub fn offset(&self, rest: Vec3) -> Vec3 {
        if self.version == 0 {
            return Vec3::ZERO;
        }
        let cells = Vec3::new((NX - 1) as f32, (NY - 1) as f32, (NZ - 1) as f32);
        let place = ((rest - self.min) / self.size * cells).clamp(Vec3::ZERO, cells);
        let i = (place.x as usize).min(NX - 2);
        let j = (place.y as usize).min(NY - 2);
        let k = (place.z as usize).min(NZ - 2);
        let t = place - Vec3::new(i as f32, j as f32, k as f32);
        let node = |i, j, k| self.nodes[index(i, j, k)];
        let line = |i, j| node(i, j, k).lerp(node(i, j, k + 1), t.z);
        let face = |i| line(i, j).lerp(line(i, j + 1), t.y);
        face(i).lerp(face(i + 1), t.x)
    }

    /// Writes into `out` the body `points` (undamaged: `rest`) as bent.
    pub fn bend(&self, points: &[Vec3], rest: &[Vec3], out: &mut [Vec3]) {
        for ((out, &point), &rest) in out.iter_mut().zip(points).zip(rest) {
            *out = point + self.offset(rest);
        }
    }

    /// How far the drawn wheel standing at `at` (car frame; only the signs of x from
    /// between the axles and of z matter) is moved, to stay in its arch: along and across
    /// the car only, so that the tyre stays on the ground.
    pub fn wheel_offset(&self, at: Vec3) -> Vec3 {
        let axle = if at.x > 0.5 * (FRONT_AXLE_X + REAR_AXLE_X) {
            FRONT_AXLE_X
        } else {
            REAR_AXLE_X
        };
        let side = 1.0_f32.copysign(at.z);
        let centre = Vec3::new(axle, WHEEL_RADIUS - CAR_REST_HEIGHT, side * ARCH_Z_M);
        let sum: Vec3 = ARCH
            .iter()
            .map(|&[x, y]| self.offset(centre + Vec3::new(x, y, 0.0)))
            .sum();
        (sum / ARCH.len() as f32).with_y(0.0)
    }

    /// How far a point of the running gear at `rest` is moved: with the body near the
    /// middle, with its wheel at the outer end, so that arms and shafts still meet it.
    pub fn gear_offset(&self, rest: Vec3) -> Vec3 {
        let out = (rest.z.abs() - GEAR_BODY_Z_M) / (GEAR_WHEEL_Z_M - GEAR_BODY_Z_M);
        let wheel = self.wheel_offset(Vec3::new(rest.x, 0.0, WHEEL_Z.copysign(rest.z)));
        self.offset(rest).lerp(wheel, smooth(out))
    }

    /// The displacements, for the state hash.
    pub fn state(&self) -> impl Iterator<Item = f32> + '_ {
        self.nodes.iter().flat_map(|n| n.to_array())
    }
}

/// The step of each node: every node is pulled towards its target and by links towards its
/// neighbours, so that the shape carries on through sill and roof. A pinned node does not
/// move along or across the car (it can still sink).
fn relax(target: &[Vec3; NODES], pinned: &[bool; NODES]) -> [Vec3; NODES] {
    let hold = |node: usize, step: Vec3| {
        if pinned[node] {
            Vec3::new(0.0, step.y, 0.0)
        } else {
            step
        }
    };
    let mut steps: [Vec3; NODES] = std::array::from_fn(|n| hold(n, target[n]));
    for _ in 0..SWEEPS {
        let before = steps;
        for i in 0..NX {
            for j in 0..NY {
                for k in 0..NZ {
                    let node = index(i, j, k);
                    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                    let mut link = |wanted: bool, other: usize| {
                        if wanted {
                            sum += before[other];
                            count += 1.0;
                        }
                    };
                    link(i > 0, node.wrapping_sub(NY * NZ));
                    link(i + 1 < NX, node + NY * NZ);
                    link(j > 0, node.wrapping_sub(NZ));
                    link(j + 1 < NY, node + NZ);
                    link(k > 0, node.wrapping_sub(1));
                    link(k + 1 < NZ, node + 1);
                    let step = (target[node] + sum * LINK) / (1.0 + LINK * count);
                    steps[node] = hold(node, step);
                }
            }
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    /// The corners of a box of the car's size.
    fn lattice() -> Lattice {
        Lattice::new(&[Vec3::new(-2.25, -0.5, -0.9), Vec3::new(2.25, 0.8, 0.9)])
    }

    fn pillar(x: f32, z: f32) -> ObstacleShape {
        ObstacleShape::new(
            Vec3::new(x, 1.0, z),
            Quat::IDENTITY,
            Vec3::new(0.4, 2.0, 0.4),
        )
    }

    #[test]
    fn straight_until_hit() {
        let lattice = lattice();
        assert_eq!(lattice.version(), 0);
        assert_eq!(lattice.offset(Vec3::new(2.0, 0.3, 0.5)), Vec3::ZERO);
        assert!(lattice.state().all(|v| v == 0.0));
    }

    #[test]
    fn a_wide_obstacle_bends_nothing() {
        let mut lattice = lattice();
        let wall = ObstacleShape::new(
            Vec3::new(2.7, 1.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(0.5, 1.5, 8.0),
        );
        lattice.hit(Vec3::X, 0.5, 14.0, &wall);
        assert_eq!(lattice.version(), 0);
        assert!(lattice.state().all(|v| v == 0.0));
    }

    #[test]
    fn a_pillar_in_the_side_draws_the_ends_on_and_leaves_the_contact() {
        let mut lattice = lattice();
        lattice.hit(Vec3::Z, 0.4, 14.0, &pillar(0.0, 1.2));
        let sill = |x| lattice.offset(Vec3::new(x, -0.5, 0.9));
        for end in [-2.25, 2.25] {
            assert!(sill(end).z > 0.08, "{}", sill(end));
        }
        assert!(sill(0.0).z.abs() < 0.02, "{}", sill(0.0));
        // The far side of an end moves like the near one: the car bends as a whole.
        let far = lattice.offset(Vec3::new(2.25, -0.5, -0.9));
        assert!((far.z - sill(2.25).z).abs() < 0.02, "{far}");
        // The roof above the hit sinks.
        assert!(lattice.offset(Vec3::new(0.0, 0.8, 0.6)).y < -0.02);
        // The other side is the mirror image.
        let mut mirrored = self::lattice();
        mirrored.hit(Vec3::NEG_Z, 0.4, 14.0, &pillar(0.0, -1.2));
        let other = mirrored.offset(Vec3::new(2.25, -0.5, -0.9));
        assert!((other.z + sill(2.25).z).abs() < 1e-5, "{other}");
    }

    #[test]
    fn a_pillar_in_the_nose_draws_the_corners_on_and_in_but_not_the_tail() {
        let mut lattice = lattice();
        lattice.hit(Vec3::X, 0.5, 14.0, &pillar(2.6, 0.0));
        for side in [-0.9, 0.9] {
            let corner = lattice.offset(Vec3::new(2.25, 0.0, side));
            assert!(corner.x > 0.06, "{corner}");
            assert!(corner.z * side < -0.01, "{corner}");
        }
        assert!(lattice.offset(Vec3::new(2.25, 0.0, 0.0)).length() < 0.02);
        assert!(lattice.offset(Vec3::new(0.0, 0.0, 0.9)).length() < 0.02);
        assert!(lattice.offset(Vec3::new(-2.25, 0.0, 0.9)).length() < 1e-3);
    }

    #[test]
    fn wheels_and_running_gear_follow_their_arches() {
        let mut lattice = lattice();
        let front = Vec3::new(FRONT_AXLE_X, -0.5, WHEEL_Z);
        let rear = Vec3::new(REAR_AXLE_X, -0.5, -WHEEL_Z);
        assert_eq!(lattice.wheel_offset(front), Vec3::ZERO);
        lattice.hit(Vec3::Z, 0.4, 14.0, &pillar(0.0, 1.2));
        for wheel in [front, rear] {
            let moved = lattice.wheel_offset(wheel);
            let arch = lattice.offset(Vec3::new(wheel.x, -0.3, wheel.z));
            assert!(moved.z > 0.05, "{moved}");
            assert!((moved.z - arch.z).abs() < 0.03, "{moved} {arch}");
            assert_eq!(moved.y, 0.0);
            // The running gear meets the wheel outside and the body in the middle.
            assert_eq!(lattice.gear_offset(wheel), moved);
            let middle = Vec3::new(wheel.x, -0.5, 0.0);
            assert_eq!(lattice.gear_offset(middle), lattice.offset(middle));
        }
        let mut nose = self::lattice();
        nose.hit(Vec3::X, 0.5, 14.0, &pillar(2.6, 0.0));
        assert!(nose.wheel_offset(front).x > 0.02);
        assert!(nose.wheel_offset(rear).length() < 1e-3);
    }

    #[test]
    fn repeats_exactly_and_stops_at_the_limit() {
        let bent = |times| {
            let mut lattice = lattice();
            for _ in 0..times {
                lattice.hit(Vec3::Z, 0.4, 14.0, &pillar(0.3, 1.2));
            }
            lattice.state().map(f32::to_bits).collect::<Vec<_>>()
        };
        assert_eq!(bent(3), bent(3));
        let often = bent(50);
        for node in often.chunks(3) {
            let node = Vec3::new(
                f32::from_bits(node[0]),
                f32::from_bits(node[1]),
                f32::from_bits(node[2]),
            );
            assert!(node.length() <= MAX_OFFSET_M + 1e-5, "{node}");
        }
    }
}
