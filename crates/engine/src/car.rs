//! Car crash prototype, physics side (spec section 3.12): flat ground, one wall, one
//! pillar, gravity and one deformable car on the wheels of `vehicle`.
//!
//! Crashes: after each physics step the contact impulses between the car and each
//! obstacle are compared with the threshold of the zone that was hit (`damage`). What
//! lies above it is handed back to the car, which therefore keeps moving into the
//! obstacle; the collision parts and the visible body are pushed in by the same distance.
//! A crumple zone so stops the car over several steps with a limited force and no bounce.
//!
//! Like `sim` and `physics`, this module has no window, GPU or wall-clock dependency, so
//! it runs headless. Units are metres, kilograms and seconds. As in `physics`, values
//! cross to rapier's own `glam` version as arrays.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    CoefficientCombineRule, ColliderBuilder, ColliderHandle, IntegrationParameters, MassProperties,
    PhysicsWorld, RigidBodyBuilder, RigidBodyHandle, Rotation as RapierRotation, SharedShape,
    Vector as RapierVec3,
};

use crate::car_body::{self, Section, Surface};
use crate::damage::{Dent, zone_for};
use crate::physics::integration_parameters;
use crate::sim::{DT, Fnv1a64};
use crate::vehicle::{CarInput, Vehicle, WHEEL_COUNT};

/// Gravitational acceleration, downwards, in m/s^2.
pub const GRAVITY: f32 = 9.81;
pub const CAR_MASS: f32 = 1500.0;
/// Height of the body centre above flat ground when the car rests on its wheels.
pub const CAR_REST_HEIGHT: f32 = 0.875;
/// Height of the centre of mass above the ground at rest (below the body centre).
const CENTRE_OF_MASS_HEIGHT: f32 = 0.6;
/// Principal inertia about x (roll), y (yaw) and z (pitch): a solid 4.5 x 1.4 x 1.8 box.
const CAR_INERTIA: Vec3 = Vec3::new(650.0, 2936.0, 2776.0);
/// The car starts here at rest, facing -x, towards the wall.
pub const CAR_START: Vec3 = Vec3::new(50.0, CAR_REST_HEIGHT, 0.0);
/// Half a turn about +y, so the car's front (+x) points along world -x.
const CAR_START_ROTATION: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);

const FRICTION: f32 = 0.6;
/// Of the static boxes; the car's parts have none, so crushed metal does not bounce.
const RESTITUTION: f32 = 0.1;

/// A contact area at least this wide (m) meets the full strength of the structure; a
/// narrower one (the pillar, a corner) goes through it more easily.
const FULL_STRENGTH_WIDTH: f32 = 1.2;
const POINT_STRENGTH: f32 = 0.6;
/// Shallower crushing than this (m) in one step is ignored.
const MIN_DENT: f32 = 0.002;
/// Steps without crushing after which a hit counts as over.
const HIT_END_STEPS: u32 = 10;

/// An immovable, axis-aligned box of the scene.
#[derive(Clone, Copy, Debug)]
pub struct StaticBox {
    pub centre: Vec3,
    pub half_extents: Vec3,
}

/// Ground slab; its top face is the plane y = 0.
pub const GROUND: StaticBox = StaticBox {
    centre: Vec3::new(0.0, -0.5, 0.0),
    half_extents: Vec3::new(100.0, 0.5, 100.0),
};
/// Wall across the car's path; the face towards the car is the plane x = 0.
pub const WALL: StaticBox = StaticBox {
    centre: Vec3::new(-0.5, 1.5, 0.0),
    half_extents: Vec3::new(0.5, 1.5, 8.0),
};
/// Square pillar beside the car's path.
pub const PILLAR: StaticBox = StaticBox {
    centre: Vec3::new(3.0, 2.0, -4.5),
    half_extents: Vec3::new(0.4, 2.0, 0.4),
};

/// Position and orientation of a body.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

/// Summary of one finished hit, for tuning.
#[derive(Clone, Copy, Debug)]
pub struct HitReport {
    /// Speed towards the obstacle when crushing began, in m/s.
    pub speed: f32,
    pub zone: &'static str,
    /// Total crush depth in metres.
    pub depth: f32,
    /// Number of steps that crushed something.
    pub steps: u32,
}

/// One point of a contact between a car part and a static box.
#[derive(Clone, Copy)]
struct Contact {
    obstacle: usize,
    part: usize,
    /// On the car, in the car frame.
    car_point: Vec3,
    /// On the obstacle, in the world.
    world_point: Vec3,
    /// World direction from the car into the obstacle.
    normal: Vec3,
    /// Normal impulse of the last step in N s.
    impulse: f32,
}

struct CollisionPart {
    collider: ColliderHandle,
    section: Section,
    /// Current hull points in the car frame.
    points: Vec<Vec3>,
    /// Depth already given, per direction: +x, -x, +y, -y, +z, -z.
    used: [f32; 6],
}

/// The index into `CollisionPart::used` for a push along `direction`.
fn face_of(direction: Vec3) -> usize {
    let size = direction.abs();
    let axis = if size.x >= size.y.max(size.z) {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    2 * axis + usize::from(direction[axis] < 0.0)
}

/// The car scene's simulation state.
pub struct CarSim {
    world: PhysicsWorld,
    car: RigidBodyHandle,
    vehicle: Vehicle,
    /// Colliders of `GROUND`, `WALL` and `PILLAR`.
    obstacles: [ColliderHandle; 3],
    parts: Vec<CollisionPart>,
    surface: Surface,
    /// Undamaged positions of `surface.points`.
    rest: Vec<Vec3>,
    /// Counts the changes of the body shape; 0 is undamaged.
    damage_version: u64,
    /// Contacts of the last step; kept to reuse the allocation.
    contacts: Vec<Contact>,
    car_points: Vec<Vec3>,
    /// The hit in progress and the steps since it last crushed something.
    hit: Option<(HitReport, u32)>,
    report: Option<HitReport>,
    start_position: Vec3,
    start_velocity: Vec3,
    ticks: u64,
}

impl Default for CarSim {
    fn default() -> Self {
        Self::new()
    }
}

impl CarSim {
    pub fn new() -> Self {
        Self::with_start(CAR_START, Vec3::ZERO)
    }

    /// Same scene with a different initial car velocity (used to test fast impacts).
    pub fn with_start_velocity(start_velocity: Vec3) -> Self {
        Self::with_start(CAR_START, start_velocity)
    }

    /// Same scene with a different initial car position and velocity.
    pub fn with_start(start_position: Vec3, start_velocity: Vec3) -> Self {
        let mut world = PhysicsWorld {
            gravity: RapierVec3::new(0.0, -GRAVITY, 0.0),
            // The sphere scene's settings, plus continuous collision detection.
            integration_parameters: IntegrationParameters {
                max_ccd_substeps: 1,
                ..integration_parameters()
            },
            ..PhysicsWorld::default()
        };
        let obstacles = [GROUND, WALL, PILLAR].map(|shape| {
            let body = RigidBodyBuilder::fixed().translation(to_rapier(shape.centre));
            let half = shape.half_extents;
            let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                .friction(FRICTION)
                .restitution(RESTITUTION);
            world.insert(body, collider).1
        });
        // All mass belongs to the body, so reshaping a part changes no handling.
        let centre_of_mass = RapierVec3::new(0.0, CENTRE_OF_MASS_HEIGHT - CAR_REST_HEIGHT, 0.0);
        let mut body = RigidBodyBuilder::dynamic()
            .translation(to_rapier(start_position))
            .linvel(to_rapier(start_velocity))
            .additional_mass_properties(MassProperties::new(
                centre_of_mass,
                CAR_MASS,
                to_rapier(CAR_INERTIA),
            ))
            .ccd_enabled(true)
            .can_sleep(false)
            .build();
        body.set_rotation(
            RapierRotation::from_array(CAR_START_ROTATION.to_array()),
            false,
        );
        let car = world.insert_body(body);
        let parts = car_body::collision_parts()
            .into_iter()
            .map(|part| {
                let shape = hull(&part.points).expect("an undamaged part has a volume");
                let collider = ColliderBuilder::new(shape)
                    .density(0.0)
                    .friction(FRICTION)
                    .restitution(0.0)
                    .restitution_combine_rule(CoefficientCombineRule::Min);
                CollisionPart {
                    collider: world.insert_collider(collider, Some(car)),
                    section: part.section,
                    points: part.points,
                    used: [0.0; 6],
                }
            })
            .collect();
        let surface = car_body::surface();
        Self {
            world,
            car,
            vehicle: Vehicle::new(car),
            obstacles,
            parts,
            rest: surface.points.clone(),
            surface,
            damage_version: 0,
            contacts: Vec::with_capacity(128),
            car_points: Vec::with_capacity(128),
            hit: None,
            report: None,
            start_position,
            start_velocity,
            ticks: 0,
        }
    }

    /// Puts the scene back to its initial state, with an undamaged car.
    pub fn reset(&mut self) {
        *self = Self::with_start(self.start_position, self.start_velocity);
    }

    /// Runs one fixed step of `DT` with the driver holding `input`.
    pub fn step(&mut self, input: CarInput) {
        self.vehicle.update(input, &mut self.world);
        let velocity_before = from_rapier(self.world.bodies[self.car].linvel());
        self.world.step();
        self.ticks += 1;
        self.crush(velocity_before);
    }

    /// Collects the contacts of the last step between the car and the static boxes.
    fn collect_contacts(&mut self) {
        self.contacts.clear();
        for (part, collision) in self.parts.iter().enumerate() {
            for pair in self.world.contact_pairs_with(collision.collider) {
                let car_first = pair.collider1 == collision.collider;
                let other = if car_first {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let Some(obstacle) = self.obstacles.iter().position(|&h| h == other) else {
                    continue;
                };
                let centre = [GROUND, WALL, PILLAR][obstacle].centre;
                for manifold in pair.solver_manifolds() {
                    if manifold.points.iter().all(|p| p.data.impulse <= 0.0) {
                        continue;
                    }
                    let normal = from_rapier(manifold.data.normal);
                    for point in &manifold.points {
                        let (mine, theirs) = if car_first {
                            (point.local_p1, point.local_p2)
                        } else {
                            (point.local_p2, point.local_p1)
                        };
                        self.contacts.push(Contact {
                            obstacle,
                            part,
                            car_point: from_rapier(mine),
                            world_point: centre + from_rapier(theirs),
                            normal: if car_first { normal } else { -normal },
                            impulse: point.data.impulse.max(0.0),
                        });
                    }
                }
            }
        }
    }

    /// Lets the structure give way where the last step's impulses exceeded it.
    fn crush(&mut self, velocity_before: Vec3) {
        self.collect_contacts();
        let mut crushed = false;
        for obstacle in 0..self.obstacles.len() {
            crushed |= self.crush_against(obstacle, velocity_before);
        }
        if !crushed && let Some((report, idle)) = &mut self.hit {
            *idle += 1;
            if *idle >= HIT_END_STEPS {
                self.report = Some(*report);
                self.hit = None;
            }
        }
    }

    /// Returns whether the contacts with one static box crushed anything.
    fn crush_against(&mut self, obstacle: usize, velocity_before: Vec3) -> bool {
        let contacts = || contacts_of(&self.contacts, obstacle);
        let total: f32 = contacts().map(|c| c.impulse).sum();
        let Some(strongest) = contacts().max_by(|a, b| a.impulse.total_cmp(&b.impulse)) else {
            return false;
        };
        let normal = contacts()
            .map(|c| c.normal * c.impulse)
            .sum::<Vec3>()
            .normalize_or_zero();
        if total <= 0.0 || normal == Vec3::ZERO {
            return false;
        }
        let rotation = self.car_pose().rotation;
        let direction = (rotation.inverse() * normal).normalize();
        let face = face_of(direction);
        let used = contacts()
            .map(|c| self.parts[c.part].used[face])
            .fold(0.0, f32::max);
        let (zone, capacity) = zone_for(self.parts[strongest.part].section, direction, used);
        if capacity < MIN_DENT {
            return false;
        }
        let (low, high) = contacts().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(low, high), c| (low.min(c.car_point), high.max(c.car_point)),
        );
        let width = (high - low).max_element();
        let strength =
            POINT_STRENGTH + (1.0 - POINT_STRENGTH) * (width / FULL_STRENGTH_WIDTH).min(1.0);
        let excess = zone.softness * (total - zone.threshold * strength);
        if excess <= 0.0 {
            return false;
        }

        // Hand the excess back to the car, but never more than would carry it further
        // than the structure can still give (a very fast car would tunnel).
        let body = &mut self.world.bodies[self.car];
        let closing = from_rapier(body.linvel()).dot(normal);
        let excess = excess.min(CAR_MASS * (capacity / DT - closing).max(0.0));
        let share = excess / total;
        let linear_before = body.linvel();
        for c in contacts_of(&self.contacts, obstacle) {
            body.apply_impulse_at_point(
                to_rapier(c.normal * (c.impulse * share)),
                to_rapier(c.world_point),
                true,
            );
        }
        // The step moved the car as if the whole impulse had acted; make up for that.
        let position = body.translation() + (body.linvel() - linear_before) * DT;
        body.set_translation(position, true);

        // Crush by as much as the car now reaches into the obstacle.
        let position = from_rapier(position);
        let depth = contacts_of(&self.contacts, obstacle)
            .map(|c| (position + rotation * c.car_point - c.world_point).dot(normal))
            .fold(0.0, f32::max)
            .min(capacity);
        if depth < MIN_DENT {
            return false;
        }
        self.car_points.clear();
        self.car_points
            .extend(contacts_of(&self.contacts, obstacle).map(|c| c.car_point));
        let dent = Dent::new(direction, &self.car_points, depth, zone.radius);
        self.apply(dent, face);

        match &mut self.hit {
            Some((report, idle)) => {
                report.depth += depth;
                report.steps += 1;
                *idle = 0;
            }
            None => {
                let report = HitReport {
                    speed: velocity_before.dot(normal),
                    zone: zone.name,
                    depth,
                    steps: 1,
                };
                self.hit = Some((report, 0));
            }
        }
        true
    }

    /// Deforms the visible body and the collision parts.
    fn apply(&mut self, dent: Dent, face: usize) {
        for (point, &rest) in self.surface.points.iter_mut().zip(&self.rest) {
            *point = dent.crumple(*point, rest);
        }
        for part in &mut self.parts {
            let mut moved = 0.0_f32;
            for point in &mut part.points {
                let new = dent.push(*point);
                moved = moved.max(new.distance(*point));
                *point = new;
            }
            if moved < MIN_DENT {
                continue;
            }
            part.used[face] += moved;
            // A hull that cannot be built keeps its previous shape.
            if let (Some(shape), Some(collider)) = (
                hull(&part.points),
                self.world.colliders.get_mut(part.collider),
            ) {
                collider.set_shape(shape);
            }
        }
        self.damage_version += 1;
    }

    /// The summary of a hit that has ended since the last call.
    pub fn take_hit_report(&mut self) -> Option<HitReport> {
        self.report.take()
    }

    /// The body surface in the car frame, as currently dented.
    pub fn body(&self) -> &Surface {
        &self.surface
    }

    /// Counts the changes of the body shape; 0 means undamaged.
    pub fn damage_version(&self) -> u64 {
        self.damage_version
    }

    /// Simulation time in seconds since the start or the last reset.
    pub fn time(&self) -> f32 {
        self.ticks as f32 * DT
    }

    pub fn car_pose(&self) -> Pose {
        let body = &self.world.bodies[self.car];
        Pose {
            position: from_rapier(body.translation()),
            rotation: Quat::from_array(body.rotation().to_array()),
        }
    }

    /// Linear and angular velocity of the car.
    pub fn car_velocity(&self) -> (Vec3, Vec3) {
        let body = &self.world.bodies[self.car];
        (from_rapier(body.linvel()), from_rapier(body.angvel()))
    }

    /// World poses of the four wheels (local z is the axle).
    pub fn wheel_poses(&self) -> [Pose; WHEEL_COUNT] {
        self.vehicle.wheel_poses(self.car_pose())
    }

    /// FNV-1a 64-bit hash of the car's state: the little-endian bytes of the f32 bits of
    /// position x, y, z, rotation x, y, z, w, linear and angular velocity x, y, z, then
    /// per wheel the suspension length, rolling angle and steering angle, then x, y, z of
    /// every body point in the car frame. The static boxes never change and are left out.
    pub fn state_hash(&self) -> u64 {
        let pose = self.car_pose();
        let (linear, angular) = self.car_velocity();
        let mut hasher = Fnv1a64::new();
        for value in pose
            .position
            .to_array()
            .into_iter()
            .chain(pose.rotation.to_array())
            .chain(linear.to_array())
            .chain(angular.to_array())
            .chain(self.vehicle.wheel_state())
            .chain(self.surface.points.iter().flat_map(|p| p.to_array()))
        {
            hasher.write(&value.to_bits().to_le_bytes());
        }
        hasher.finish()
    }
}

/// The fixed input of `--ticks <n> --headless-hash --car`, by tick: 1 s nothing, 6 s
/// throttle (the car crashes into the wall at about 60 km/h), 3 s brake / reverse, 2 s
/// throttle and left, 1 s throttle and right, 1 s handbrake with throttle and left, then
/// nothing.
pub fn scripted_input(tick: u64) -> CarInput {
    let none = CarInput::default();
    let throttle = CarInput {
        throttle: true,
        ..none
    };
    match tick {
        60..420 => throttle,
        420..600 => CarInput {
            reverse: true,
            ..none
        },
        600..720 => CarInput {
            left: true,
            ..throttle
        },
        720..780 => CarInput {
            right: true,
            ..throttle
        },
        780..840 => CarInput {
            left: true,
            handbrake: true,
            ..throttle
        },
        _ => none,
    }
}

fn contacts_of(contacts: &[Contact], obstacle: usize) -> impl Iterator<Item = &Contact> {
    contacts.iter().filter(move |c| c.obstacle == obstacle)
}

/// The convex hull of points in the car frame.
fn hull(points: &[Vec3]) -> Option<SharedShape> {
    let mut converted = [RapierVec3::ZERO; 16];
    let converted = converted.get_mut(..points.len())?;
    for (out, &p) in converted.iter_mut().zip(points) {
        *out = to_rapier(p);
    }
    SharedShape::convex_hull(converted)
}

fn to_rapier(v: Vec3) -> RapierVec3 {
    RapierVec3::from_array(v.to_array())
}

fn from_rapier(v: RapierVec3) -> Vec3 {
    Vec3::from_array(v.to_array())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };
    const THROTTLE: CarInput = CarInput {
        throttle: true,
        ..NONE
    };
    const REVERSE: CarInput = CarInput {
        reverse: true,
        ..NONE
    };

    fn run(sim: &mut CarSim, input: CarInput, ticks: u32) {
        for _ in 0..ticks {
            sim.step(input);
            let pose = sim.car_pose();
            assert!(pose.position.is_finite() && pose.rotation.is_finite());
            let (linear, angular) = sim.car_velocity();
            assert!(linear.is_finite() && angular.is_finite());
        }
    }

    /// Speed along the car's own front direction.
    fn forward_speed(sim: &CarSim) -> f32 {
        sim.car_velocity().0.dot(sim.car_pose().rotation * Vec3::X)
    }

    fn up(sim: &CarSim) -> Vec3 {
        sim.car_pose().rotation * Vec3::Y
    }

    /// A car that has settled on its suspension.
    fn settled() -> CarSim {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 180);
        sim
    }

    /// Checks that the car neither moves nor turns over one second. Positions are compared
    /// because the velocity read after a step is not zero for a car resting on its
    /// suspension: the wheel impulses come before the solver adds gravity.
    fn assert_still(sim: &mut CarSim) {
        let before = sim.car_pose();
        run(sim, CarInput::default(), 60);
        let after = sim.car_pose();
        let moved = after.position.distance(before.position);
        assert!(moved < 0.01, "moved {moved} m");
        assert!(after.rotation.angle_between(before.rotation) < 0.005);
    }

    /// Smallest world x among the body's points.
    fn min_body_x(sim: &CarSim) -> f32 {
        let pose = sim.car_pose();
        sim.body()
            .points
            .iter()
            .map(|&p| (pose.position + pose.rotation * p).x)
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn starts_at_rest_facing_the_wall() {
        let sim = CarSim::new();
        let pose = sim.car_pose();
        assert_eq!(pose.position, CAR_START);
        assert!((pose.rotation * Vec3::X - Vec3::NEG_X).length() < 1e-6);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
    }

    #[test]
    fn settles_on_its_suspension_without_drifting() {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 900);
        assert_still(&mut sim);
        let pose = sim.car_pose();
        assert!(
            (pose.position.y - CAR_REST_HEIGHT).abs() < 0.03,
            "height {}",
            pose.position.y
        );
        let drift = (pose.position - CAR_START) * Vec3::new(1.0, 0.0, 1.0);
        assert!(drift.length() < 0.1, "drift {drift}");
        assert!(up(&sim).y > 0.9999);
        for wheel in sim.wheel_poses() {
            assert!(
                (wheel.position.y - crate::vehicle::WHEEL_RADIUS).abs() < 0.03,
                "wheel centre {}",
                wheel.position.y
            );
        }
    }

    #[test]
    fn throttle_passes_50_km_h_within_5_seconds() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 300);
        assert!(forward_speed(&sim) > 50.0 / 3.6, "{}", forward_speed(&sim));
        let pose = sim.car_pose();
        assert!(pose.position.x < CAR_START.x - 30.0, "{}", pose.position);
        assert!(pose.position.z.abs() < 0.5, "{}", pose.position);
    }

    #[test]
    fn steering_turns_the_expected_way() {
        // Facing -x, the driver's left is +z.
        for (left, sign) in [(true, 1.0), (false, -1.0)] {
            let mut sim = settled();
            run(&mut sim, THROTTLE, 90);
            let turn = CarInput {
                left,
                right: !left,
                ..THROTTLE
            };
            run(&mut sim, turn, 90);
            let pose = sim.car_pose();
            assert!(pose.position.z * sign > 0.5, "{}", pose.position);
            assert!((pose.rotation * Vec3::X).z * sign > 0.2);
            // The body leans to the outside of the turn and stays on its wheels.
            assert!(up(&sim).z * sign < -0.03, "up {}", up(&sim));
            assert!(up(&sim).y > 0.9);
        }
    }

    #[test]
    fn hard_turns_at_speed_do_not_roll_the_car_over() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            for _ in 0..60 {
                run(&mut sim, turn, 1);
                assert!(up(&sim).y > 0.9, "up {}", up(&sim));
            }
        }
    }

    #[test]
    fn brakes_stop_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 180);
        let start = sim.car_pose().position;
        let fast = forward_speed(&sim);
        assert!(fast > 8.0, "{fast}");
        // Braking ends when the speed is low enough for reverse to take over.
        let mut ticks = 0;
        while forward_speed(&sim) > 0.5 {
            run(&mut sim, REVERSE, 1);
            ticks += 1;
            assert!(ticks < 180, "still {} m/s", forward_speed(&sim));
        }
        let distance = sim.car_pose().position.distance(start);
        assert!(distance < fast * fast / 8.0, "{distance} m from {fast} m/s");
        run(&mut sim, NONE, 300);
        assert_still(&mut sim);
    }

    #[test]
    fn handbrake_stops_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        let handbrake = CarInput {
            handbrake: true,
            ..NONE
        };
        run(&mut sim, handbrake, 300);
        assert!(forward_speed(&sim).abs() < 0.1, "{}", forward_speed(&sim));
    }

    #[test]
    fn reverse_drives_backwards_and_throttle_brakes_it() {
        let mut sim = settled();
        run(&mut sim, REVERSE, 180);
        let speed = forward_speed(&sim);
        assert!((-9.0..-3.0).contains(&speed), "{speed}");
        assert!(sim.car_pose().position.x > CAR_START.x + 4.0);
        run(&mut sim, THROTTLE, 120);
        assert!(forward_speed(&sim) > 0.0);
    }

    /// Runs `input` for 600 ticks; returns the smallest x any corner of the body reached
    /// (the wall face is at x = 0).
    fn deepest_x(sim: &mut CarSim, input: CarInput) -> f32 {
        let mut deepest = f32::MAX;
        for _ in 0..600 {
            run(sim, input, 1);
            deepest = deepest.min(min_body_x(sim));
        }
        deepest
    }

    #[test]
    fn driving_into_the_wall_does_not_pass_through() {
        let mut sim = CarSim::new();
        let deepest = deepest_x(&mut sim, THROTTLE);
        assert!(deepest < 0.1, "never reached the wall: {deepest}");
        assert!(deepest > -0.25, "sank into the wall: {deepest}");
        assert!(sim.car_pose().position.x > 0.0);
    }

    #[test]
    fn fast_car_does_not_tunnel_through_the_wall() {
        for speed in [30.0, 80.0, 150.0] {
            let mut sim = CarSim::with_start_velocity(Vec3::new(-speed, 0.0, 0.0));
            // No throttle: after the bounce a driven car would circle round the wall.
            let deepest = deepest_x(&mut sim, NONE);
            assert!(deepest < 0.1, "speed {speed}: never reached the wall");
            let x = sim.car_pose().position.x;
            assert!(x > 0.0, "speed {speed}: ended at x {x}");
        }
    }

    #[test]
    fn same_hash_twice_and_after_reset() {
        let drive = |sim: &mut CarSim| {
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
        };
        let mut a = CarSim::new();
        let mut b = CarSim::new();
        drive(&mut a);
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
        b.reset();
        assert_eq!(b.state_hash(), CarSim::new().state_hash());
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    /// Largest movement of any body point from its undamaged position.
    fn deepest_dent(sim: &CarSim) -> f32 {
        sim.body()
            .points
            .iter()
            .zip(&sim.rest)
            .map(|(p, rest)| p.distance(*rest))
            .fold(0.0, f32::max)
    }

    /// Tail and nose of the body in the car frame.
    fn extent(sim: &CarSim) -> (f32, f32) {
        let x = sim.body().points.iter().map(|p| p.x);
        (
            x.clone().fold(f32::MAX, f32::min),
            x.fold(f32::MIN, f32::max),
        )
    }

    /// Drives into the wall nose first at `speed` km/h, starting just before it. Returns
    /// the scene and the largest speed away from the wall.
    fn crash(speed: f32) -> (CarSim, f32) {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::with_start(start, Vec3::NEG_X * (speed / 3.6));
        let mut bounce = 0.0_f32;
        for _ in 0..120 {
            run(&mut sim, NONE, 1);
            bounce = bounce.max(sim.car_velocity().0.x);
            assert!(min_body_x(&sim) > -0.25, "{}", min_body_x(&sim));
        }
        (sim, bounce)
    }

    #[test]
    fn a_front_hit_at_50_km_h_shortens_the_nose_and_keeps_the_cell() {
        let (mut sim, bounce) = crash(50.0);
        let (tail, nose) = extent(&sim);
        let shortened = car_body::HALF_LENGTH - nose;
        let report = sim.take_hit_report().expect("a report");
        println!("nose -{shortened:.3} m, bounce {bounce:.2} m/s, {report:?}");
        assert!((0.3..0.85).contains(&shortened), "{shortened}");
        assert!(report.steps >= 4, "{report:?}");
        assert!(bounce < 1.5, "{bounce}");
        assert_eq!(tail, -car_body::HALF_LENGTH);
        for (p, rest) in sim.body().points.iter().zip(&sim.rest) {
            if rest.x.abs() <= 0.9 {
                assert_eq!(p, rest, "the passenger cell moved");
            }
        }
        assert!(up(&sim).y > 0.9);
    }

    #[test]
    fn a_rear_hit_shortens_the_tail() {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::with_start(start, Vec3::NEG_X * 12.0);
        sim.world.bodies[sim.car].set_rotation(RapierRotation::IDENTITY, true);
        run(&mut sim, NONE, 90);
        let (tail, nose) = extent(&sim);
        assert!(tail > -car_body::HALF_LENGTH + 0.2, "{tail}");
        assert_eq!(nose, car_body::HALF_LENGTH);
    }

    #[test]
    fn light_taps_leave_no_dent_and_hits_grow_with_speed() {
        let mut last = 0.0;
        for speed in [3.0, 5.0, 15.0, 30.0, 50.0, 80.0] {
            let (sim, bounce) = crash(speed);
            let depth = deepest_dent(&sim);
            println!("{speed} km/h: dent {depth:.3} m, bounce {bounce:.2} m/s");
            if speed <= 5.0 {
                assert_eq!(sim.damage_version(), 0, "{speed} km/h: {depth}");
            } else {
                assert!(depth > last, "{speed} km/h: {depth}");
            }
            assert!(bounce < 3.0, "{speed} km/h: {bounce}");
            last = depth;
        }
    }

    #[test]
    fn driving_braking_resting_and_small_drops_leave_no_dent() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        run(&mut sim, REVERSE, 150);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            run(&mut sim, turn, 45);
        }
        assert_eq!(sim.damage_version(), 0);
        for height in [0.3, 0.6] {
            let mut sim = CarSim::with_start(CAR_START + Vec3::Y * height, Vec3::ZERO);
            run(&mut sim, NONE, 240);
            assert_eq!(sim.damage_version(), 0, "drop of {height} m");
        }
    }

    #[test]
    fn a_side_hit_dents_the_panels_only() {
        // Sideways into the pillar, whose near face is at z = -4.1.
        let start = Vec3::new(PILLAR.centre.x, CAR_REST_HEIGHT, -2.8);
        let mut sim = CarSim::with_start(start, Vec3::NEG_Z * 9.0);
        run(&mut sim, NONE, 90);
        let depth = deepest_dent(&sim);
        println!("side hit: dent {depth:.3} m");
        assert!((0.08..0.45).contains(&depth), "{depth}");
        assert_eq!(
            extent(&sim),
            (-car_body::HALF_LENGTH, car_body::HALF_LENGTH)
        );
        for (p, rest) in sim.body().points.iter().zip(&sim.rest) {
            if rest.z.abs() <= 0.55 {
                assert_eq!(p, rest, "the core moved");
            }
        }
    }

    #[test]
    fn repeated_hits_accumulate_and_stay_clamped() {
        let limit = crate::damage::CRUMPLE.max_depth + crate::damage::CORE.max_depth;
        let mut sim = CarSim::with_start(Vec3::new(2.6, CAR_REST_HEIGHT, 0.0), Vec3::ZERO);
        let mut noses = vec![car_body::HALF_LENGTH];
        for _ in 0..8 {
            // Back to the same spot and hit again, keeping the damage.
            let body = &mut sim.world.bodies[sim.car];
            body.set_translation(RapierVec3::new(2.6, CAR_REST_HEIGHT, 0.0), true);
            body.set_rotation(
                RapierRotation::from_array(CAR_START_ROTATION.to_array()),
                true,
            );
            body.set_angvel(RapierVec3::ZERO, true);
            body.set_linvel(RapierVec3::new(-9.0, 0.0, 0.0), true);
            run(&mut sim, NONE, 60);
            noses.push(extent(&sim).1);
        }
        println!("noses: {noses:?}, deepest {}", deepest_dent(&sim));
        assert!(noses.windows(2).all(|n| n[1] <= n[0] + 0.02), "{noses:?}");
        assert!(noses[2] < noses[1] - 0.05, "{noses:?}");
        assert!(noses[8] > car_body::HALF_LENGTH - limit - 0.05, "{noses:?}");
        assert!(deepest_dent(&sim) < limit + 0.1);
    }

    #[test]
    fn a_crashed_car_still_drives_and_reset_repairs_it() {
        let (mut sim, _) = crash(50.0);
        let start = sim.car_pose().position;
        run(&mut sim, REVERSE, 120);
        run(&mut sim, NONE, 60);
        assert!(sim.car_pose().position.x > start.x + 2.0);
        assert!(up(&sim).y > 0.99);
        sim.reset();
        assert_eq!(sim.damage_version(), 0);
        assert_eq!(deepest_dent(&sim), 0.0);
    }

    #[test]
    fn the_scripted_run_includes_a_crash() {
        let mut sim = CarSim::new();
        for tick in 0..1000 {
            sim.step(scripted_input(tick));
        }
        assert!(deepest_dent(&sim) > 0.2, "{}", deepest_dent(&sim));
        assert!(up(&sim).y > 0.9);
    }
}
