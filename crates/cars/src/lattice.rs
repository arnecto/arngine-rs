//! Whole-body bending (spec section 3.12, option B of `docs/RESEARCH_DEFORMATION.md`): a
//! coarse lattice over the car's undamaged bounding box whose nodes keep a permanent
//! displacement, so that a hit on a narrow obstacle bends the silhouette, sill and roof.
//! It is not a node-beam model: no masses, velocities or time; it changes only on a
//! crushing step. It moves what is drawn, through `wheel_bend` shifts and turns the wheels
//! (`damage::DriveDamage`), and bends the collision hulls, which follow it at a limited
//! rate (`follow`). The damage logic works on the unbent body (`unbend`).
//! Only exact arithmetic (+ - * / and square roots), so it is deterministic.
//! Car frame: +x forward, +y up, +z right.
//!
//! The contact region stays where it is, and the rest of the car moves on towards the
//! obstacle: with a hit on a side the ends (a banana in plan view), with a hit on an end
//! the corners of that end. An obstacle as wide as the car leaves nothing to move.

use glam::{Mat3A, Vec3, Vec3A};

use crate::car::CAR_REST_HEIGHT;
use crate::damage::ObstacleShape;
use crate::vehicle::{FRONT_AXLE_X, REAR_AXLE_X, WHEEL_RADIUS, WHEEL_Z};

/// Nodes along x, y and z.
const NX: usize = 9;
const NY: usize = 4;
const NZ: usize = 5;
const NODES: usize = NX * NY * NZ;
const CELLS: usize = (NX - 1) * (NY - 1) * (NZ - 1);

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
/// The derivative of the bend jumps from one cell of the lattice to the next; within this
/// distance of the face between them (m) the normals take a mean of both, as normals
/// recomputed from the bent triangles do.
const BLEND_M: f32 = 0.03;

fn index(i: usize, j: usize, k: usize) -> usize {
    (i * NY + j) * NZ + k
}

/// 0 up to 0, 1 from 1 on, smooth in between.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the bent frame does to one wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelBend {
    /// The mounting's movement along and across the car (m).
    pub shift: Vec3,
    /// The frame's turn in plan view (rad, small angle), positive to the left.
    pub yaw: f32,
    /// The frame's roll (rad, small angle), positive with the right side down.
    pub roll: f32,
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

    /// The place on the unbent body of the point `bent` of the bent one, to within the
    /// change of the bend over a small distance.
    pub fn unbend(&self, bent: Vec3) -> Vec3 {
        bent - self.offset(bent - self.offset(bent))
    }

    /// Moves every node towards that of `target` by at most `most` metres. Returns whether
    /// anything moved.
    pub fn follow(&mut self, target: &Lattice, most: f32) -> bool {
        if self.nodes == target.nodes {
            return false;
        }
        for (node, &to) in self.nodes.iter_mut().zip(&target.nodes) {
            let by = to - *node;
            let length = by.length();
            *node = if length > most {
                *node + by * (most / length)
            } else {
                to
            };
        }
        self.version = target.version;
        true
    }

    /// Writes into `out` the body `points` (undamaged: `rest`) as bent.
    pub fn bend(&self, points: &[Vec3], rest: &[Vec3], out: &mut [Vec3]) {
        for ((out, &point), &rest) in out.iter_mut().zip(points).zip(rest) {
            *out = point + self.offset(rest);
        }
    }

    /// How far the wheel standing at `at` (car frame; only the signs of x from
    /// between the axles and of z matter) is moved, to stay in its arch: along and across
    /// the car only, so that the tyre stays on the ground.
    pub fn wheel_offset(&self, at: Vec3) -> Vec3 {
        let centre = arch_centre(at);
        let sum: Vec3 = ARCH
            .iter()
            .map(|&[x, y]| self.offset(centre + Vec3::new(x, y, 0.0)))
            .sum();
        (sum / ARCH.len() as f32).with_y(0.0)
    }

    /// What the bend does to the wheel standing at `at` (as for `wheel_offset`): where its
    /// mounting goes, and how the frame there is turned. The turn is the slope of the
    /// sideways movement between the two ends of the arch, the roll that of the vertical
    /// movement between the two sides of the roof at the axle.
    pub fn wheel_bend(&self, at: Vec3) -> WheelBend {
        let centre = arch_centre(at);
        let half = Vec3::X * ARCH[ARCH.len() - 1][0];
        let slope = (self.offset(centre + half).z - self.offset(centre - half).z) / (2.0 * half.x);
        let roof = Vec3::new(centre.x, self.min.y + self.size.y, ARCH_Z_M);
        let drop = self.offset(roof).y - self.offset(roof.with_z(-ARCH_Z_M)).y;
        WheelBend {
            shift: self.wheel_offset(at),
            yaw: -slope,
            roll: -drop / (2.0 * ARCH_Z_M),
        }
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

/// The middle of the arch round the wheel at `at`, at the arches' distance from the
/// middle line.
fn arch_centre(at: Vec3) -> Vec3 {
    let axle = if at.x > 0.5 * (FRONT_AXLE_X + REAR_AXLE_X) {
        FRONT_AXLE_X
    } else {
        REAR_AXLE_X
    };
    let side = 1.0_f32.copysign(at.z);
    Vec3::new(axle, WHEEL_RADIUS - CAR_REST_HEIGHT, side * ARCH_Z_M)
}

/// The cofactor matrix of the deformation whose displacement has the derivative
/// `gradient`: the cross product of two moved edges is this times that of the edges.
fn cofactor(gradient: Mat3A) -> Mat3A {
    let moved = Mat3A::IDENTITY + gradient;
    Mat3A::from_cols(
        moved.y_axis.cross(moved.z_axis),
        moved.z_axis.cross(moved.x_axis),
        moved.x_axis.cross(moved.y_axis),
    )
}

/// The bend within one cell as a polynomial of the place in it (0 to 1 along each axis),
/// but for its constant: the factors of x, y, z, xy, xz, yz and xyz.
#[derive(Clone, Copy)]
struct Cell([Vec3A; 7]);

impl Cell {
    /// The derivative along `axis`, at the place `t`.
    fn slope(&self, axis: usize, t: Vec3) -> Vec3A {
        let [x, y, z, xy, xz, yz, xyz] = self.0;
        match axis {
            0 => x + xy * t.y + xz * t.z + xyz * (t.y * t.z),
            1 => y + xy * t.x + yz * t.z + xyz * (t.x * t.z),
            _ => z + xz * t.x + yz * t.y + xyz * (t.x * t.y),
        }
    }
}

fn cell_index(at: [usize; 3]) -> usize {
    (at[0] * (NY - 1) + at[1]) * (NZ - 1) + at[2]
}

/// The derivative of `Lattice::offset`, with the cells expanded once for many points.
struct Slopes {
    cells: [Cell; CELLS],
    min: Vec3,
    /// Cells per metre, and their number, along each axis.
    scale: Vec3,
    count: Vec3,
}

impl Slopes {
    fn new(lattice: &Lattice) -> Self {
        let count = Vec3::new((NX - 1) as f32, (NY - 1) as f32, (NZ - 1) as f32);
        let mut cells = [Cell([Vec3A::ZERO; 7]); CELLS];
        for i in 0..NX - 1 {
            for j in 0..NY - 1 {
                for k in 0..NZ - 1 {
                    let node = |a, b, c| Vec3A::from(lattice.nodes[index(i + a, j + b, k + c)]);
                    let origin = node(0, 0, 0);
                    let [x, y, z] = [node(1, 0, 0), node(0, 1, 0), node(0, 0, 1)];
                    let [xy, xz, yz] = [node(1, 1, 0), node(1, 0, 1), node(0, 1, 1)];
                    cells[cell_index([i, j, k])] = Cell([
                        x - origin,
                        y - origin,
                        z - origin,
                        xy - x - y + origin,
                        xz - x - z + origin,
                        yz - y - z + origin,
                        node(1, 1, 1) - xy - xz - yz + x + y + z - origin,
                    ]);
                }
            }
        }
        Self {
            cells,
            min: lattice.min,
            scale: count / lattice.size,
            count,
        }
    }

    /// A column per axis; 0 along an axis on which `rest` lies outside the lattice.
    fn gradient(&self, rest: Vec3) -> Mat3A {
        let raw = (rest - self.min) * self.scale;
        let place = raw.clamp(Vec3::ZERO, self.count);
        let cell = [
            (place.x as usize).min(NX - 2),
            (place.y as usize).min(NY - 2),
            (place.z as usize).min(NZ - 2),
        ];
        let t = place - Vec3::new(cell[0] as f32, cell[1] as f32, cell[2] as f32);
        let here = &self.cells[cell_index(cell)];
        let mut columns = [Vec3A::ZERO; 3];
        for (axis, column) in columns.iter_mut().enumerate() {
            // A millimetre of play, so that the outermost points count as inside.
            let play = self.scale[axis] * 0.001;
            if raw[axis] < -play || raw[axis] > self.count[axis] + play {
                continue;
            }
            let mut slope = here.slope(axis, t);
            let face = place[axis].round();
            let from_face = (place[axis] - face).abs() / self.scale[axis];
            if from_face < BLEND_M && face > 0.0 && face < self.count[axis] {
                let mut beyond = cell;
                beyond[axis] = 2 * face as usize - 1 - cell[axis];
                let other = self.cells[cell_index(beyond)].slope(axis, t);
                slope = other.lerp(slope, 0.5 + 0.5 * from_face / BLEND_M);
            }
            *column = slope * self.scale[axis];
        }
        Mat3A::from_cols(columns[0], columns[1], columns[2])
    }
}

/// How the points of a mesh are moved.
#[derive(Clone, Copy)]
pub enum Moved {
    /// As `Lattice::offset` says.
    WithBody,
    /// As `Lattice::gear_offset` says.
    AsRunningGear,
}

/// What turns the unbent normal at each point of one mesh into the bent one, but for its
/// length; kept until the lattice changes.
pub struct NormalTurns {
    /// The lattice nodes the turns were made for.
    nodes: [Vec3; NODES],
    /// Empty while the lattice is straight.
    turns: Vec<Mat3A>,
}

impl NormalTurns {
    /// For a mesh of `points` points; nothing is turned until `update`.
    pub fn new(points: usize) -> Self {
        Self {
            nodes: [Vec3::ZERO; NODES],
            turns: Vec::with_capacity(points),
        }
    }

    /// Brings the turns at the undamaged positions `rest` up to date with `lattice`.
    pub fn update(&mut self, lattice: &Lattice, rest: &[Vec3], moved: Moved) {
        // By the nodes, not by the version, which starts again after a reset.
        if self.nodes == lattice.nodes {
            return;
        }
        self.nodes = lattice.nodes;
        self.turns.clear();
        if self.nodes == [Vec3::ZERO; NODES] {
            return;
        }
        let slopes = Slopes::new(lattice);
        match moved {
            Moved::WithBody => self
                .turns
                .extend(rest.iter().map(|&at| cofactor(slopes.gradient(at)))),
            Moved::AsRunningGear => self.turns.extend(rest.iter().map(|&at| {
                let span = GEAR_WHEEL_Z_M - GEAR_BODY_Z_M;
                let out = ((at.z.abs() - GEAR_BODY_Z_M) / span).clamp(0.0, 1.0);
                let mut gradient = slopes.gradient(at) * (1.0 - smooth(out));
                // The share of the wheel changes across the car.
                if out > 0.0 && out < 1.0 {
                    let wheel = lattice.wheel_offset(Vec3::new(at.x, 0.0, WHEEL_Z.copysign(at.z)));
                    let slope = 6.0 * out * (1.0 - out) / span * 1.0_f32.copysign(at.z);
                    gradient.z_axis += Vec3A::from((wheel - lattice.offset(at)) * slope);
                }
                cofactor(gradient)
            })),
        }
    }

    /// By point; empty while nothing is to be turned.
    pub fn get(&self) -> &[Mat3A] {
        &self.turns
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
    use crate::shading::{self, Shading};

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
    fn a_bent_frame_turns_the_axles_against_each_other() {
        let wheels = [
            Vec3::new(FRONT_AXLE_X, 0.0, -WHEEL_Z),
            Vec3::new(FRONT_AXLE_X, 0.0, WHEEL_Z),
            Vec3::new(REAR_AXLE_X, 0.0, -WHEEL_Z),
            Vec3::new(REAR_AXLE_X, 0.0, WHEEL_Z),
        ];
        let mut lattice = lattice();
        assert!(
            wheels
                .iter()
                .all(|&w| lattice.wheel_bend(w) == WheelBend::default())
        );
        // A pillar in the right side: the front turns right, the rear left, so that both
        // steer the car to the right.
        lattice.hit(Vec3::Z, 0.4, 14.0, &pillar(0.0, 1.2));
        let bends = wheels.map(|w| lattice.wheel_bend(w));
        println!("{bends:?}");
        for (i, bend) in bends.iter().enumerate() {
            let front = if i < 2 { 1.0 } else { -1.0 };
            assert!(bend.yaw * front < -0.03, "wheel {i}: {bend:?}");
            assert_eq!(bend.shift, lattice.wheel_offset(wheels[i]));
        }
        // The other side is the mirror image.
        let mut mirrored = self::lattice();
        mirrored.hit(Vec3::NEG_Z, 0.4, 14.0, &pillar(0.0, -1.2));
        for (i, bend) in bends.iter().enumerate() {
            let other = mirrored.wheel_bend(wheels[i ^ 1]);
            assert!((other.yaw + bend.yaw).abs() < 1e-5, "{other:?} {bend:?}");
            assert!((other.roll + bend.roll).abs() < 1e-5, "{other:?} {bend:?}");
            assert!((other.shift.z + bend.shift.z).abs() < 1e-5);
        }
    }

    /// The surface of the box of `lattice`, each side a grid of triangles about 5 cm wide.
    fn gridded_box() -> Vec<[Vec3; 3]> {
        let (min, max) = (Vec3::new(-2.25, -0.5, -0.9), Vec3::new(2.25, 0.8, 0.9));
        let mut triangles = Vec::new();
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let cells = |a: usize| ((max[a] - min[a]) / 0.05).ceil() as u32;
            for (side, end) in [(false, min), (true, max)] {
                for i in 0..cells(u) {
                    for j in 0..cells(v) {
                        let at = |di, dj| {
                            let mut p = end;
                            p[u] = min[u] + (max[u] - min[u]) * (i + di) as f32 / cells(u) as f32;
                            p[v] = min[v] + (max[v] - min[v]) * (j + dj) as f32 / cells(v) as f32;
                            p
                        };
                        let [a, b, c, d] = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
                        // Counter-clockwise from outside.
                        let both = if side {
                            [[a, b, c], [a, c, d]]
                        } else {
                            [[a, c, b], [a, d, c]]
                        };
                        triangles.extend(both);
                    }
                }
            }
        }
        triangles
    }

    #[test]
    fn turned_normals_match_those_of_the_bent_surface() {
        let triangles = gridded_box();
        let (points, faces) = shading::weld(&triangles);
        let shading_of = |points: &[Vec3]| {
            let mut shading = Shading::new(points.len(), faces.iter().map(|&f| (f, 0)));
            shading.update(points, |_| true);
            shading
        };
        let straight = shading_of(&points);
        for (direction, at) in [
            (Vec3::Z, pillar(0.0, 1.2)),
            (Vec3::NEG_Z, pillar(0.7, -1.2)),
            (Vec3::X, pillar(2.6, 0.0)),
        ] {
            let mut lattice = lattice();
            for _ in 0..2 {
                lattice.hit(direction, 0.4, 14.0, &at);
            }
            type Parts = (fn(&Lattice, Vec3) -> Vec3, Moved);
            let body: Parts = (Lattice::offset, Moved::WithBody);
            let gear: Parts = (Lattice::gear_offset, Moved::AsRunningGear);
            let mid = 0.5 * (FRONT_AXLE_X + REAR_AXLE_X);
            for (offset, moved, running_gear) in [(body.0, body.1, false), (gear.0, gear.1, true)] {
                let bent: Vec<Vec3> = points.iter().map(|&p| p + offset(&lattice, p)).collect();
                let mut turns = NormalTurns::new(points.len());
                turns.update(&lattice, &points, moved);
                let again = shading_of(&bent);
                let (mut worst, mut sum, mut untouched, mut count) = (0.0_f32, 0.0, 0.0, 0.0);
                for (face, corners) in faces.iter().enumerate() {
                    // The running gear changes wheels in the middle of the car, where it
                    // has no triangles; and after hard hits its far side is squeezed
                    // until it folds over, where no normal means much.
                    let odd = |&p: &u32| {
                        let at = points[p as usize];
                        let step = Vec3::Z * 0.06;
                        let across = offset(&lattice, at + step) - offset(&lattice, at - step);
                        (at.x - mid).abs() < 0.11 || 1.0 + across.z / (2.0 * step.z) < 0.5
                    };
                    if running_gear && corners.iter().any(odd) {
                        continue;
                    }
                    let exact = again.normals(face);
                    let turned = straight.turned_normals(face, turns.get());
                    for ((a, b), c) in exact.iter().zip(turned).zip(straight.normals(face)) {
                        let error = a.angle_between(b).to_degrees();
                        worst = worst.max(error);
                        sum += error;
                        untouched += a.angle_between(c).to_degrees();
                        count += 1.0;
                    }
                }
                let (mean, untouched) = (sum / count, untouched / count);
                println!("worst {worst} mean {mean} unturned {untouched}");
                assert!(mean < 0.5, "{mean}");
                // The running gear is sheared so hard that 5 cm triangles differ from the
                // derivative at a point.
                assert!(running_gear || worst < 6.0, "{worst}");
                // Without the turn they would be far off.
                assert!(untouched > 4.0 * mean, "{untouched} {mean}");
            }
        }
    }

    #[test]
    fn turns_follow_the_lattice_and_are_none_while_it_is_straight() {
        let points = [Vec3::new(2.0, 0.3, 0.5), Vec3::new(-2.0, 0.0, -0.5)];
        let mut turns = NormalTurns::new(points.len());
        turns.update(&lattice(), &points, Moved::WithBody);
        assert!(turns.get().is_empty());
        let mut bent = lattice();
        bent.hit(Vec3::Z, 0.4, 14.0, &pillar(0.0, 1.2));
        turns.update(&bent, &points, Moved::WithBody);
        assert_eq!(turns.get().len(), 2);
        assert!(!turns.get()[0].abs_diff_eq(Mat3A::IDENTITY, 0.01));
        // A reset straightens the car.
        turns.update(&lattice(), &points, Moved::WithBody);
        assert!(turns.get().is_empty());
    }

    #[test]
    fn a_follower_arrives_in_steps_and_unbend_undoes_the_bend() {
        let mut bent = lattice();
        bent.hit(Vec3::Z, 0.4, 14.0, &pillar(0.0, 1.2));
        let mut follower = lattice();
        assert!(follower.follow(&bent, 0.01));
        assert!(follower.state().all(|v| v.abs() <= 0.01));
        let mut steps = 1;
        while follower.follow(&bent, 0.01) {
            steps += 1;
        }
        assert!((2..=56).contains(&steps), "{steps}");
        assert!(follower.state().eq(bent.state()));
        for rest in [Vec3::new(2.0, 0.3, 0.8), Vec3::new(-2.2, -0.4, -0.9)] {
            let back = follower.unbend(rest + follower.offset(rest));
            assert!(back.distance(rest) < 0.05, "{rest} {back}");
        }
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
