//! What two cars do to each other in one step (spec section 3.12, "Damage between cars").
//!
//! The two structures stand in series, so one impulse acts on both. The pair yields where
//! the weaker of them does; what lies above that is handed back to both cars (equal and
//! opposite at the same places, so nothing is added to the momentum of the two), and they
//! move on into each other. The overlap is shared out by how far each structure is over
//! its own threshold; one that holds acts as a wall. Each car is then dented as by a box:
//! the bounding box of what the other presses into it, standing where the two bodies meet.

use glam::Vec3;
use rapier3d::prelude::PhysicsWorld;

use super::{
    Against, Block, Car, Contact, Crush, IMPACT_GAP_STEPS, IMPACT_MIN_SPEED, MIN_DENT, Other,
    Resistance, SimEvent, StepCarry, contacts_with, face_of,
};
use crate::debris::Debris;
use crate::paint_damage::{PaintDamage, Rub};
use engine::module::base::{Pose, from_rapier, to_rapier};
use engine::module::time::DT;

/// The points of a car's collision parts within this distance (m) of the foremost one
/// towards the other car are the face that is pressed into it. What lies farther back (the
/// body behind the nose) is wider and has not reached the other car.
const FACE_DEPTH_M: f32 = 0.35;
/// How much of what a structure bears against a flat obstacle it bears against another car,
/// whose edges and hard places do not meet it evenly.
const UNEVEN: f32 = 0.85;
/// The box that stands for a car is nowhere thinner than twice this (m).
const MIN_HALF_M: f32 = 0.05;

/// Cars whose centres are farther apart than this and the way they go in one step (m) do
/// not touch in it: twice the farthest any point of a car is from its centre, and more.
const REACH_M: f32 = 6.0;
/// Contacts nearer than this (m) are found anyway.
const NEAR_M: f32 = 0.02;

/// Before the physics step: cars that may crash into each other in it look ahead by the way
/// they go, so that they are stopped where they meet. The library's continuous collision
/// detection sweeps the cars against the boxes only, and at 50 km/h a car would be found
/// 0.2 m inside the other, at 150 km/h beyond the place it hit. Cars that are apart are not
/// touched, so that they run as they would alone.
pub(super) fn look_ahead(cars: &[Car], world: &mut PhysicsWorld) {
    for car in cars {
        let motion = &car.carry;
        let ahead = cars
            .iter()
            .filter(|other| other.index != car.index)
            .map(|other| {
                let way = motion.linear.distance(other.carry.linear) * DT;
                let near = motion.centre.distance(other.carry.centre) < REACH_M + way;
                if near && way > NEAR_M { way } else { 0.0 }
            })
            .fold(0.0, f32::max);
        if let Some(body) = world.bodies.get_mut(car.car)
            && body.soft_ccd_prediction() != ahead
        {
            body.set_soft_ccd_prediction(ahead);
        }
    }
}

/// The contacts of the last step between two cars, added up.
struct Push {
    /// World direction from the first car into the second.
    normal: Vec3,
    /// The net impulse of the step along it, in N s.
    impulse: f32,
    /// The mean of the contact points, weighted by impulse, in the world.
    point: Vec3,
    /// How fast the cars approached each other before the step (m/s): at `point`, and at
    /// the contact where they did so fastest.
    closing: f32,
    fastest: f32,
}

/// A car's structure giving way by a depth (m; 0 where it holds).
struct Yield {
    resistance: Resistance,
    depth: f32,
}

/// Lets two cars that touched in the last step crush each other, wears their paint where
/// they rub, and reports the beginning of a touch as an impact of each of them.
pub(super) fn crash(a: &mut Car, b: &mut Car, world: &mut PhysicsWorld, debris: &mut Debris) {
    let push = pushed(a, b);
    let fresh = a.quiet_cars[b.index] > 0;
    report_impact(a, b.index, push.as_ref(), 1.0);
    report_impact(b, a.index, push.as_ref(), -1.0);
    let Some(push) = push else {
        return;
    };
    let yielded = give_way(a, b, world, &push, fresh);
    let depths = yielded
        .as_ref()
        .map_or([0.0; 2], |sides| sides.each_ref().map(|side| side.depth));

    // Where the two bodies meet along the normal once both have given way: at the deepest
    // contact, the surface of the second car less its share.
    let (pose_a, pose_b) = (a.pose(world), b.pose(world));
    let deepest = contacts_with(&a.contacts, Against::Car(b.index)).map(|c| {
        let theirs = at(pose_b, c.other_point).dot(push.normal);
        (at(pose_a, c.car_point).dot(push.normal) - theirs, theirs)
    });
    let Some((_, surface)) = deepest.max_by(|x, y| x.0.total_cmp(&y.0)) else {
        return;
    };
    let meeting = surface + depths[1];
    // Both from the shapes the cars crashed with.
    let block_a = block_of(b, pose_b, &a.contacts, pose_a, -push.normal, -meeting);
    let block_b = block_of(a, pose_a, &b.contacts, pose_b, push.normal, meeting);

    let (index_a, index_b) = (a.index, b.index);
    if let Some([side_a, side_b]) = yielded {
        let total = side_a.depth + side_b.depth;
        for (car, other, side, normal, block) in [
            (&mut *a, index_b, side_a, push.normal, block_a),
            (&mut *b, index_a, side_b, -push.normal, block_b),
        ] {
            if side.depth < MIN_DENT {
                continue;
            }
            let crush = Crush {
                against: Against::Car(other),
                resistance: side.resistance,
                normal,
                depth: side.depth,
                closing: push.closing,
                felt: push.closing * side.depth / total,
                velocity: car.carry.linear,
                block: Some(block),
            };
            car.give_way(world, debris, &crush);
            car.carry.crushed = true;
            let direction = side.resistance.direction;
            if face_of(direction) / 2 == 2 {
                car.detachable.jam(direction.z > 0.0);
            }
        }
    }

    let (motion_a, motion_b) = (a.carry, b.carry);
    rub(a, world, index_b, block_a, push.normal, motion_b);
    rub(b, world, index_a, block_b, -push.normal, motion_a);
}

/// Adds up the contacts between two cars; `None` if they did not press on each other.
fn pushed(a: &Car, b: &Car) -> Option<Push> {
    let contacts = || contacts_with(&a.contacts, Against::Car(b.index)).filter(|c| c.impulse > 0.0);
    let (net, point, total) = contacts().fold(
        (Vec3::ZERO, Vec3::ZERO, 0.0),
        |(net, point, total), c: &Contact| {
            (
                net + c.normal * c.impulse,
                point + c.world_point * c.impulse,
                total + c.impulse,
            )
        },
    );
    let impulse = net.length();
    if !impulse.is_finite() || impulse <= 0.0 {
        return None;
    }
    let point = point / total;
    let approach = |at: Vec3| speed_at(&a.carry, at) - speed_at(&b.carry, at);
    let normal = net / impulse;
    Some(Push {
        normal,
        impulse,
        point,
        closing: approach(point).dot(normal),
        fastest: contacts()
            .map(|c| approach(c.world_point).dot(c.normal))
            .fold(0.0, f32::max),
    })
}

/// The velocity of a car's place `at` (in the world) before the step.
fn speed_at(motion: &StepCarry, at: Vec3) -> Vec3 {
    motion.linear + motion.angular.cross(at - motion.centre)
}

/// The place `p` of a body's frame in the world.
fn at(pose: Pose, p: Vec3) -> Vec3 {
    pose.position + pose.rotation * p
}

/// Reports an impact of `car` on the car `other` if they touch again after
/// `IMPACT_GAP_STEPS` steps without; `side` is 1 for the first car of the pair, -1 for the
/// second.
fn report_impact(car: &mut Car, other: usize, push: Option<&Push>, side: f32) {
    let quiet = &mut car.quiet_cars[other];
    let Some(push) = push else {
        *quiet = quiet.saturating_add(1);
        return;
    };
    if *quiet >= IMPACT_GAP_STEPS && push.fastest >= IMPACT_MIN_SPEED {
        car.step_events.push(SimEvent::Impact {
            car: car.index,
            other_car: Some(other),
            position: push.point,
            normal: push.normal * side,
            speed: push.fastest,
            impulse: push.impulse,
            ground: false,
        });
    }
    *quiet = 0;
}

/// Hands both cars back what the weaker structure does not bear and shares out how far
/// they then overlap. `None` if both structures hold.
fn give_way(
    a: &Car,
    b: &Car,
    world: &mut PhysicsWorld,
    push: &Push,
    fresh: bool,
) -> Option<[Yield; 2]> {
    let mut sides = [
        a.resistance(a.pose(world).rotation, Against::Car(b.index), push.normal)?,
        b.resistance(b.pose(world).rotation, Against::Car(a.index), -push.normal)?,
    ];
    for side in &mut sides {
        side.threshold *= UNEVEN;
    }
    // How far each is over its threshold, as a share of it; one with nothing left to give
    // holds. The one farther over is the weaker one.
    let over = sides.map(|s| {
        if s.capacity < MIN_DENT {
            0.0
        } else {
            (push.impulse / s.threshold - 1.0).max(0.0)
        }
    });
    if over == [0.0; 2] {
        return None;
    }
    let weaker = &sides[usize::from(over[1] > over[0])];
    let room = [0, 1].map(|i| {
        if over[i] > 0.0 {
            sides[i].capacity
        } else {
            0.0
        }
    });
    let borne = weaker.threshold
        * if fresh {
            1.0 + lateness(a, b, world, push)
        } else {
            1.0
        };
    if !hand_back(
        a,
        b,
        world,
        push,
        (weaker.softness, borne),
        room[0] + room[1],
    ) {
        return None;
    }

    let (pose_a, pose_b) = (a.pose(world), b.pose(world));
    let overlap = overlap(a, b, pose_a, pose_b, push.normal).min(room[0] + room[1]);
    if overlap < MIN_DENT {
        return None;
    }
    let depths = share_out(overlap, over, room);
    let [side_a, side_b] = sides;
    Some([
        Yield {
            resistance: side_a,
            depth: depths[0],
        },
        Yield {
            resistance: side_b,
            depth: depths[1],
        },
    ])
}

/// Splits `depth` in proportion to `over`, neither share above its `room` (the rest goes to
/// the other). A share too small for a dent goes to the other as well.
fn share_out(depth: f32, over: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    let first = (depth * over[0] / (over[0] + over[1])).min(room[0]);
    let second = (depth - first).min(room[1]);
    let first = (depth - second).min(room[0]);
    if first < MIN_DENT {
        [0.0, depth.min(room[1])]
    } else if second < MIN_DENT {
        [depth.min(room[0]), 0.0]
    } else {
        [first, second]
    }
}

/// How far `a` reaches into `b` along `normal` at the deepest of their contacts (negative
/// while they are apart).
fn overlap(a: &Car, b: &Car, pose_a: Pose, pose_b: Pose, normal: Vec3) -> f32 {
    contacts_with(&a.contacts, Against::Car(b.index))
        .map(|c| (at(pose_a, c.car_point) - at(pose_b, c.other_point)).dot(normal))
        .fold(f32::MIN, f32::max)
}

/// How fast `a` approaches `b` now, at the middle of their contacts (m/s).
fn closing(a: &Car, b: &Car, world: &PhysicsWorld, push: &Push) -> f32 {
    let speed =
        |car: &Car| from_rapier(world.bodies[car.car].velocity_at_point(to_rapier(push.point)));
    (speed(a) - speed(b)).dot(push.normal)
}

/// The cars meet in the course of the first step in which they touch, not at its beginning
/// (`look_ahead` finds the contact before), or have already entered each other if it was not
/// foreseen. How much longer than this step the structures give way by its end, in steps
/// (-1 to 1; negative: shorter).
fn lateness(a: &Car, b: &Car, world: &PhysicsWorld, push: &Push) -> f32 {
    let now = overlap(a, b, a.pose(world), b.pose(world), push.normal);
    let entered = now - closing(a, b, world, push) * DT;
    (entered / (push.closing * DT).max(1e-3)).clamp(-1.0, 1.0)
}

/// Takes back from both cars, at the contacts, what the weaker structure (of `softness`)
/// does not bear (`borne`, N s) of the step's impulse, and moves them as if they had never
/// felt it. Returns whether the cars are then still approaching (else nothing is changed).
///
/// The speed at which they go on is limited in two ways. It is not more than `room` metres
/// per step, so that no car passes through what is left of the other. And it is not more
/// than the speed before the step less what the structure takes: the impulse that the solver
/// reports is higher where it also pushes the cars apart, which must not speed them up.
///
/// The solver has rubbed the cars against each other by the whole impulse. What stays of it
/// bears less friction, so the part above that is taken back as well.
fn hand_back(
    a: &Car,
    b: &Car,
    world: &mut PhysicsWorld,
    push: &Push,
    (softness, borne): (f32, f32),
    room: f32,
) -> bool {
    let give = |world: &mut PhysicsWorld, share: f32| {
        for (car, side) in [(a, share), (b, -share)] {
            let body = &mut world.bodies[car.car];
            for c in contacts_with(&a.contacts, Against::Car(b.index)) {
                body.apply_impulse_at_point(
                    to_rapier(c.normal * (c.impulse * side)),
                    to_rapier(c.world_point),
                    true,
                );
            }
        }
    };
    let before = [a, b].map(|car| {
        let body = &world.bodies[car.car];
        (body.linvel(), body.angvel())
    });
    let slow = closing(a, b, world, push);
    // The whole impulse back at first, to see what it does to the speed.
    give(world, 1.0);
    let gain = closing(a, b, world, push) - slow;
    let per_impulse = gain / push.impulse;
    let speed = (slow + softness * (push.impulse - borne) * per_impulse)
        .min(softness * (push.closing - borne * per_impulse))
        .min(room / DT);
    if gain <= 0.0 || speed <= slow.max(0.0) {
        for (car, (linear, angular)) in [a, b].into_iter().zip(before) {
            let body = &mut world.bodies[car.car];
            body.set_linvel(linear, true);
            body.set_angvel(angular, true);
        }
        return false;
    }
    let mut share = (speed - slow) / gain;
    // What friction the impulse that stays can bear, and the rest of it back to both.
    let friction = friction_between(a, b, push.normal);
    let rubbed = friction.length();
    let most: f32 = contacts_with(&a.contacts, Against::Car(b.index))
        .map(|c| c.grip * c.impulse)
        .sum();
    if rubbed > most * (1.0 - share) {
        let mut free = |impulse: Vec3| {
            for (car, impulse) in [(a, impulse), (b, -impulse)] {
                let (impulse, point) = (to_rapier(impulse), to_rapier(push.point));
                world.bodies[car.car].apply_impulse_at_point(impulse, point, true);
            }
            closing(a, b, world, push)
        };
        // Taking friction back also turns the cars, which changes how fast they approach at
        // the contacts, and so how much of the impulse has to stay for the speed above. Both
        // depend linearly on each other: with `turn` the approach by all of the friction,
        // slow + share * gain + turn * (1 - most * (1 - share) / rubbed) = speed.
        let turn = free(friction) - (slow + gain);
        let bears = most / rubbed;
        let coupled = (speed - slow - turn * (1.0 - bears)) / (gain + turn * bears);
        if gain + turn * bears > 0.0 && (0.0..=1.0).contains(&coupled) {
            share = coupled;
        }
        free(friction * -(bears * (1.0 - share)).min(1.0));
    }
    give(world, share - 1.0);
    for (car, (linear, _)) in [a, b].into_iter().zip(before) {
        let body = &mut world.bodies[car.car];
        let position = body.translation() + (body.linvel() - linear) * DT;
        body.set_translation(position, true);
    }
    true
}

/// The impulse (N s) by which `a` dragged `b` along with it across `normal` in the physics
/// step, by friction; `b` held `a` back by the same.
///
/// It is known from the motion of each of the two (`friction::share_out`), less well where
/// one of them touches other things too: the smaller one counts, and none if they do not
/// oppose each other.
fn friction_between(a: &Car, b: &Car, normal: Vec3) -> Vec3 {
    let felt = |car: &Car, other: &Car| {
        contacts_with(&car.contacts, Against::Car(other.index))
            .map(|c| c.friction)
            .sum::<Vec3>()
            .reject_from_normalized(normal)
    };
    let (by_a, by_b) = (-felt(a, b), felt(b, a));
    if by_a.dot(by_b) <= 0.0 {
        Vec3::ZERO
    } else if by_a.length_squared() < by_b.length_squared() {
        by_a
    } else {
        by_b
    }
}

/// The box that stands for `car` (at `pose`) against another car at `other_pose`, in that
/// car's frame: around the face of its touching collision parts towards the other car and
/// as deep as those parts. `contacts` are the other car's, `towards` is the world direction
/// from `car` to it, and `reach` how far along that direction the box stands.
fn block_of(
    car: &Car,
    pose: Pose,
    contacts: &[Contact],
    other_pose: Pose,
    towards: Vec3,
    reach: f32,
) -> Block {
    let along = pose.rotation.inverse() * towards;
    let mut touching = 0_u32;
    // The contacts themselves are on the face in any case.
    let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for c in contacts_with(contacts, Against::Car(car.index)) {
        if let Other::Car { part, .. } = c.other {
            touching |= 1 << part;
        }
        low = low.min(c.other_point);
        high = high.max(c.other_point);
    }
    let points = || {
        let parts = (0..).zip(&car.parts);
        parts
            .filter(move |&(i, _)| touching & (1 << i) != 0)
            .flat_map(|(_, part)| part.shape_points.iter().copied())
    };
    let front = points().map(|p| p.dot(along)).fold(f32::MIN, f32::max);
    let depth_axis = face_of(along) / 2;
    for p in points() {
        if front - p.dot(along) < FACE_DEPTH_M {
            low = low.min(p);
            high = high.max(p);
        } else {
            low[depth_axis] = low[depth_axis].min(p[depth_axis]);
            high[depth_axis] = high[depth_axis].max(p[depth_axis]);
        }
    }
    let half_extents = ((high - low) * 0.5).max(Vec3::splat(MIN_HALF_M));
    let centre = at(pose, (low + high) * 0.5);
    let ahead = centre.dot(towards) + along.abs().dot(half_extents);
    let centre = centre + towards * (reach - ahead);
    let into_other = other_pose.rotation.inverse();
    Block {
        centre: into_other * (centre - other_pose.position),
        rotation: into_other * pose.rotation,
        half_extents,
    }
}

/// Wears the paint of `car` where it presses or slides against the car `other`, which
/// stands as `block` against it along `normal` (in the world) and moved as `motion` before
/// the step. Looks only.
fn rub(
    car: &mut Car,
    world: &PhysicsWorld,
    other: usize,
    block: Block,
    normal: Vec3,
    motion: StepCarry,
) {
    let pose = car.pose(world);
    let into_car = pose.rotation.inverse();
    let contacts = || contacts_with(&car.contacts, Against::Car(other));
    let (carried, count) = contacts().fold((Vec3::ZERO, 0_u32), |(sum, count), c| {
        (
            sum + c.car_point - car.hull_bend.unbend(c.car_point),
            count + 1,
        )
    });
    // The motion against the other car, about this car's centre.
    let own = car.carry;
    let rub = Rub {
        shape: block.shape(carried / count.max(1) as f32),
        normal: into_car * normal,
        linear: into_car * (own.linear - speed_at(&motion, own.centre)),
        angular: into_car * (own.angular - motion.angular),
        centre: from_rapier(world.bodies[car.car].local_center_of_mass()),
    };
    if rub.wears(rub.speeds(contacts().map(|c| c.car_point))) {
        let detached = PaintDamage::detached(car.detachable.all());
        car.paint.rub_body(&rub, &car.surface.points, detached);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, OnceLock};

    use glam::Quat;

    use super::*;
    use crate::car::{CAR_REST_HEIGHT, CarSim, CarSpawn, FRICTION, Layout, WALL};
    use crate::car_model::{self, CarModel};
    use crate::car_params::CarParams;
    use crate::car_type::CarType;
    use crate::vehicle::CarInput;
    use engine::module::base::GRAVITY;
    use engine::module::obstacle::ObstacleKind;
    use engine::module::world::ObjectId;

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };

    fn assets() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    /// The model and the car data file of a type, read once.
    fn kit(car_type: CarType) -> (Arc<CarModel>, CarParams) {
        static KITS: OnceLock<Vec<(Arc<CarModel>, CarParams)>> = OnceLock::new();
        let kits = KITS.get_or_init(|| {
            CarType::all()
                .map(|car_type| {
                    let model = car_model::load(&assets().join(car_type.model_file()), car_type);
                    let params = CarParams::load(&assets().join(car_type.data_file()));
                    (
                        Arc::new(model.expect("the model loads")),
                        params.expect("the data are valid"),
                    )
                })
                .collect()
        });
        kits[car_type.index()].clone()
    }

    /// One car of a crash: its type, place (x, z), heading in degrees (0 faces +x, 90 faces
    /// -z) and speed forward in km/h.
    type Start = (CarType, [f32; 2], f32, f32);

    /// A scene without obstacles with a car for each of `starts`, already moving.
    fn scene(starts: &[Start]) -> CarSim {
        let spawns: Vec<CarSpawn> = (0..)
            .zip(starts)
            .map(|(i, &(car_type, [x, z], heading, _))| CarSpawn {
                id: super::super::CarId(ObjectId::from_raw(i + 1)),
                car_type,
                number: i + 1,
                pose: Pose {
                    position: Vec3::new(x, CAR_REST_HEIGHT, z),
                    rotation: Quat::from_rotation_y(heading.to_radians()),
                },
                launch: Default::default(),
            })
            .collect();
        let builds = starts
            .iter()
            .zip(&spawns)
            .map(|(&(model_type, _, heading, speed), spawn)| {
                let (model, params) = kit(model_type);
                super::super::CarBuild {
                    id: spawn.id,
                    model: Some(model),
                    model_type,
                    params,
                    paint: None,
                    start_velocity: Quat::from_rotation_y(heading.to_radians())
                        * Vec3::X
                        * (speed / 3.6),
                }
            })
            .collect();
        let layout = Layout {
            driven: spawns[0].id,
            cars: spawns,
            obstacles: Default::default(),
        };
        CarSim::build_reusing(layout, builds, Default::default())
    }

    /// A scene with obstacles of its own: a wall across the way of a car that comes from +x.
    fn against_wall(car_type: CarType, speed: f32) -> CarSim {
        let mut sim = scene(&[(car_type, [6.0, 0.0], 180.0, speed)]);
        let wall = Pose {
            position: WALL.centre,
            rotation: Quat::IDENTITY,
        };
        assert!(sim.add_obstacle(ObstacleKind::Wall, wall).is_some());
        sim
    }

    /// `first` drives at `speed` into the side of `second`.
    fn side_hit(first: CarType, second: CarType, speed: f32) -> CarSim {
        scene(&[
            (first, [6.0, 0.0], 180.0, speed),
            (second, [0.0, 0.0], -90.0, 0.0),
        ])
    }

    /// The deepest dent of a car's surface.
    fn dent(car: &Car) -> f32 {
        let points = car.surface.points.iter().zip(&car.rest);
        points
            .map(|(p, rest)| p.distance(*rest))
            .fold(0.0, f32::max)
    }

    /// The momentum of all cars.
    fn momentum(sim: &CarSim) -> Vec3 {
        let cars = sim.system.cars.iter();
        cars.map(|car| car.velocity(&sim.world.physics).0 * car.params.mass.mass_kg)
            .sum()
    }

    /// What a run came to, for each of its (one to three) cars.
    #[derive(Debug, Default)]
    struct Outcome {
        dent: [f32; 3],
        /// The crush depths of the hit reports, added up.
        crush: [f32; 3],
        /// The highest that the centre rose above its place at rest, and the lowest it sank.
        rise: [f32; 3],
        sink: [f32; 3],
        /// The least upward part of the car's up direction.
        upright: [f32; 3],
        /// The last step in which anything was crushed.
        last_crush: usize,
    }

    /// Runs `sim` for `steps` steps with `input` and checks what holds for every crash: all
    /// numbers finite, no car faster than the fastest one at the start, no momentum made:
    /// while the cars touch only each other, a step changes the horizontal momentum of all
    /// together by no more than their tyres can, by the load that the ground bears in it (a
    /// crash exchanges up to twenty times as much between them).
    fn run(sim: &mut CarSim, steps: usize, input: CarInput, name: &str) -> Outcome {
        let mut out = Outcome {
            upright: [1.0; 3],
            ..Outcome::default()
        };
        let speed = |car: &Car, sim: &CarSim| car.velocity(&sim.world.physics).0.length();
        let start = sim
            .system
            .cars
            .iter()
            .map(|c| speed(c, sim))
            .fold(0.0, f32::max);
        let mass: f32 = sim.system.cars.iter().map(|c| c.params.mass.mass_kg).sum();
        let weight = mass * GRAVITY * DT;
        let driven = input != NONE;
        for step in 0..steps {
            let before = momentum(sim);
            sim.step(input);
            let mut contacts = sim.system.cars.iter().flat_map(|c| &c.contacts);
            if contacts.all(|c| matches!(c.other, Other::Car { .. })) {
                let change = momentum(sim) - before;
                let (sideways, load) = (change.with_y(0.0).length(), change.y + weight);
                assert!(
                    sideways < 1.2 * load + 50.0,
                    "{name}, step {step}: {change} N s, load {load}"
                );
            }
            for (i, car) in sim.system.cars.iter().enumerate() {
                let (v, w) = car.velocity(&sim.world.physics);
                assert!(v.is_finite() && w.is_finite(), "{name}");
                assert!(driven || v.length() < start + 0.3, "{name}: {v}");
                let pose = car.pose(&sim.world.physics);
                let height = pose.position.y - CAR_REST_HEIGHT;
                out.rise[i] = out.rise[i].max(height);
                out.sink[i] = out.sink[i].max(-height);
                out.upright[i] = out.upright[i].min((pose.rotation * Vec3::Y).y);
                if car.carry.crushed {
                    out.last_crush = step;
                }
            }
            while let Some(report) = sim.take_hit_report() {
                out.crush[report.car] += report.depth;
            }
        }
        for (i, car) in sim.system.cars.iter().enumerate() {
            out.dent[i] = dent(car);
        }
        out
    }

    /// No car jumped, sank into the ground or rolled over.
    fn assert_on_wheels(out: &Outcome, name: &str) {
        let on_wheels =
            (0..3).all(|i| out.rise[i] < 0.15 && out.sink[i] < 0.2 && out.upright[i] > 0.9);
        assert!(on_wheels, "{name}: {out:?}");
    }

    #[test]
    fn a_side_hit_at_50_crushes_the_nose_and_the_doors() {
        let mut sim = side_hit(CarType::SEDAN, CarType::CROSSOVER, 50.0);
        let out = run(&mut sim, 240, NONE, "side");
        let [nose, side, _] = out.dent;
        assert!((0.08..0.30).contains(&nose), "{out:?}");
        assert!((0.15..0.35).contains(&side), "{out:?}");
        // The dent of the struck car is in its doors, on the side of the hit.
        let struck = &sim.system.cars[1];
        let points = struck.surface.points.iter().zip(&struck.rest);
        let (_, place) = points
            .map(|(p, rest)| (p.distance(*rest), *rest))
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .expect("the body has points");
        assert!(place.x.abs() < 1.5 && place.z < -0.5, "{place}");
        // It was pushed away, and both came to rest.
        assert!(struck.pose(&sim.world.physics).position.x < -1.0);
        assert_on_wheels(&out, "side");
        assert!(out.last_crush < 30, "{out:?}");
        let places =
            |sim: &CarSim| [0, 1].map(|i| sim.system.cars[i].pose(&sim.world.physics).position);
        let before = places(&sim);
        run(&mut sim, 120, NONE, "at rest");
        for (now, before) in places(&sim).into_iter().zip(before) {
            assert!(now.distance(before) < 0.02, "moved from {before} to {now}");
        }
    }

    #[test]
    fn a_head_on_hit_crushes_both_noses_about_as_a_wall_does() {
        let mut sim = scene(&[
            (CarType::SEDAN, [5.0, 0.0], 180.0, 30.0),
            (CarType::CROSSOVER, [-4.0, 0.5], 0.0, 30.0),
        ]);
        let both = run(&mut sim, 200, NONE, "head-on");
        assert_on_wheels(&both, "head-on");
        for (i, car_type) in [CarType::SEDAN, CarType::CROSSOVER].into_iter().enumerate() {
            let wall = run(&mut against_wall(car_type, 30.0), 200, NONE, "wall");
            let ratio = both.dent[i] / wall.dent[0];
            assert!((0.7..1.6).contains(&ratio), "{both:?} {wall:?}");
        }
        assert!((both.crush[0] - both.crush[1]).abs() < 0.05, "{both:?}");
    }

    #[test]
    fn a_gentle_push_dents_nothing() {
        // From close by, since a car that coasts so slowly soon stands.
        for (name, heading, from) in [
            ("side", -90.0, 3.6),
            ("front", 0.0, 5.0),
            ("rear", 180.0, 5.0),
        ] {
            for speed in [5.0, 10.0] {
                let mut sim = scene(&[
                    (CarType::SEDAN, [from, 0.0], 180.0, speed),
                    (CarType::CROSSOVER, [0.0, 0.0], heading, 0.0),
                ]);
                let out = run(&mut sim, 240, NONE, name);
                assert_eq!(out.dent, [0.0; 3], "{name} at {speed}");
                assert!(sim.system.cars.iter().all(|c| c.damage_version == 0));
                assert!(
                    sim.system.cars[0].quiet_cars[1] < u8::MAX,
                    "{name} at {speed}: the cars never met"
                );
            }
        }
    }

    #[test]
    fn cars_that_rest_against_each_other_are_not_crushed_on() {
        // Crashed, then pushed on by the engine for five seconds.
        let mut sim = side_hit(CarType::SEDAN, CarType::CROSSOVER, 50.0);
        run(&mut sim, 120, NONE, "crash");
        let versions = |sim: &CarSim| [0, 1].map(|i| sim.system.cars[i].damage_version);
        let before = versions(&sim);
        let gas = CarInput {
            throttle: true,
            ..NONE
        };
        run(&mut sim, 300, gas, "pushing");
        assert_eq!(versions(&sim), before, "pushing crushed the cars further");
        assert_eq!(sim.system.cars[0].quiet_cars[1], 0, "the cars came apart");

        // One falls on the roof of the other, dents it, and stays lying there.
        let mut sim = scene(&[
            (CarType::SEDAN, [0.0, 0.0], 0.0, 0.0),
            (CarType::CROSSOVER, [30.0, 0.0], 0.0, 0.0),
        ]);
        let upper = sim.system.cars[1].car;
        let above = to_rapier(Vec3::Y * (CAR_REST_HEIGHT + 2.4));
        sim.world.physics.bodies[upper].set_translation(above, true);
        for _ in 0..180 {
            sim.step(NONE);
        }
        let before = versions(&sim);
        assert!(before[0] > 0, "the fall dented nothing");
        run(&mut sim, 300, NONE, "lying");
        assert_eq!(versions(&sim), before, "lying on it crushed the car");
        assert_eq!(
            sim.system.cars[1].quiet_cars[0], 0,
            "it does not lie on the other"
        );
    }

    #[test]
    fn crashes_of_all_directions_and_speeds_stay_sound() {
        let mut faster = [[0.0; 2]; 3];
        for speed in [20.0, 50.0, 80.0] {
            for (first, second) in [
                (CarType::SEDAN, CarType::CROSSOVER),
                (CarType::CROSSOVER, CarType::SEDAN),
            ] {
                for (k, heading) in [-90.0, 0.0, 180.0].into_iter().enumerate() {
                    let name = format!("{} at {speed}, {heading}", first.name());
                    let mut sim = scene(&[
                        (first, [6.0, 0.3], 180.0, speed),
                        (second, [0.0, 0.0], heading, 0.0),
                    ]);
                    let out = run(&mut sim, 150, NONE, &name);
                    assert_on_wheels(&out, &name);
                    assert!(out.last_crush < 60, "{name}: {out:?}");
                    // No deeper than the zones give, and deeper the faster.
                    assert!(out.dent.iter().all(|d| *d < 0.8), "{name}: {out:?}");
                    let sum = out.dent[0] + out.dent[1];
                    let slot = &mut faster[k][usize::from(first == CarType::CROSSOVER)];
                    assert!(sum >= *slot, "{name}: {sum} after {slot}");
                    *slot = sum;
                }
            }
        }
        assert!(faster.iter().flatten().all(|d| *d > 0.4), "{faster:?}");
    }

    #[test]
    fn a_struck_car_slides_on_when_its_sill_touches_the_ground() {
        // The library gave this contact a sideways direction (see `car::ground`): the pair
        // stopped at once, the crossover rose by 0.48 m and both were crushed again.
        let mut sim = side_hit(CarType::CROSSOVER, CarType::SEDAN, 80.0);
        let out = run(&mut sim, 200, NONE, "sill");
        assert_on_wheels(&out, "sill");
        assert!(out.last_crush < 30, "{out:?}");
    }

    #[test]
    fn a_crash_gives_an_event_and_a_report_for_each_car() {
        let mut sim = side_hit(CarType::SEDAN, CarType::CROSSOVER, 50.0);
        let (mut events, mut reports) = (Vec::new(), Vec::new());
        for step in 0..120 {
            sim.step(NONE);
            for event in sim.step_events() {
                if let &SimEvent::Impact {
                    car,
                    other_car: Some(other),
                    normal,
                    speed,
                    ground,
                    ..
                } = event
                {
                    assert!(!ground);
                    events.push((step, car, other, normal, speed));
                }
            }
            while let Some(report) = sim.take_hit_report() {
                reports.push((report.car, report.other_car));
            }
        }
        let [first, second] = events[..] else {
            panic!("{events:?}");
        };
        assert_eq!((first.0, first.1, first.2), (second.0, 0, 1));
        assert_eq!((second.1, second.2), (1, 0));
        assert!(first.3.x < -0.9 && first.3 == -second.3, "{events:?}");
        assert!((first.4 - 13.2).abs() < 1.0 && first.4 == second.4);
        reports.sort_unstable();
        assert_eq!(reports, [(0, Some(1)), (1, Some(0))]);
    }

    #[test]
    fn three_cars_in_a_row_all_take_part() {
        let mut sim = scene(&[
            (CarType::SEDAN, [6.0, 0.0], 180.0, 80.0),
            (CarType::CROSSOVER, [0.0, 0.0], 180.0, 0.0),
            (CarType::SEDAN, [-5.2, 0.0], 180.0, 0.0),
        ]);
        let out = run(&mut sim, 240, NONE, "row");
        assert_on_wheels(&out, "row");
        assert!(out.dent.iter().all(|d| *d > 0.05), "{out:?}");
        assert!(out.last_crush < 60, "{out:?}");
    }

    #[test]
    fn the_overlap_goes_to_the_weaker_and_no_deeper_than_there_is_room() {
        let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-6;
        assert!(close(share_out(0.2, [3.0, 1.0], [1.0, 1.0]), [0.15, 0.05]));
        // One that holds is a wall to the other.
        assert!(close(share_out(0.2, [0.0, 1.0], [0.0, 1.0]), [0.0, 0.2]));
        // What one has no room for goes to the other, either way.
        assert!(close(share_out(0.2, [3.0, 1.0], [0.1, 1.0]), [0.1, 0.1]));
        assert!(close(share_out(0.2, [1.0, 3.0], [1.0, 0.1]), [0.1, 0.1]));
        assert!(close(share_out(0.5, [1.0, 1.0], [0.1, 0.1]), [0.1, 0.1]));
    }

    /// The tangential impulse between two cars in the last step over the normal one that
    /// they felt in the end, and that normal one (N s). `None` where the cars did not press
    /// on each other or did so in different directions, whose normal impulses cannot be told
    /// from friction.
    fn rubbing(sim: &CarSim) -> Option<(f32, f32)> {
        let push = pushed(&sim.system.cars[0], &sim.system.cars[1])?;
        let mut contacts = contacts_with(&sim.system.cars[0].contacts, Against::Car(1));
        if contacts.any(|c| c.impulse > 0.0 && c.normal.dot(push.normal) < 0.98) {
            return None;
        }
        // After the tyres and the air, which act before the physics step.
        let [a, b] = [0, 1].map(|i| {
            let car = &sim.system.cars[i];
            let change =
                car.velocity(&sim.world.physics).0 - car.carry.linear + Vec3::Y * GRAVITY * DT;
            change * car.params.mass.mass_kg
        });
        let felt = (b - a) * 0.5;
        let normal = felt.dot(push.normal);
        Some(((felt - push.normal * normal).length() / normal, normal))
    }

    /// While the cars crush each other, they rub by the impulse that is left of the push and
    /// not by the whole of it, which would be friction of up to twice the coefficient.
    #[test]
    fn crushing_cars_rub_no_more_than_their_friction() {
        let mut slid = 0;
        for (name, starts) in SLIDING {
            let mut sim = scene(&starts);
            for step in 0..60 {
                sim.step(NONE);
                let crushed = sim.system.cars.iter().any(|car| car.carry.crushed);
                if let Some((ratio, normal)) = rubbing(&sim).filter(|r| crushed && r.1 > 500.0) {
                    println!("{name}, step {step}: {ratio:.2} of {normal:.0} N s");
                    assert!(ratio < FRICTION + 0.03, "{name}, step {step}: {ratio}");
                    slid += usize::from(ratio > FRICTION - 0.03);
                }
            }
        }
        // Neither has the friction gone: where the cars slide it is all used.
        assert!(slid >= SLIDING.len(), "{slid} steps");
    }

    /// Crashes in which the cars slide along each other.
    const SLIDING: [(&str, [Start; 2]); 5] = [
        (
            "50 into the side of a car at 30",
            [
                (CarType::SEDAN, [6.0, 0.0], 180.0, 50.0),
                (CarType::CROSSOVER, [0.0, -3.0], -90.0, 30.0),
            ],
        ),
        (
            "50 into the side of a car at 50",
            [
                (CarType::SEDAN, [6.0, 0.0], 180.0, 50.0),
                (CarType::CROSSOVER, [0.0, -5.0], -90.0, 50.0),
            ],
        ),
        (
            "80 into the side of a car at 50",
            [
                (CarType::CROSSOVER, [6.0, 0.0], 180.0, 80.0),
                (CarType::SEDAN, [0.0, -3.0], -90.0, 50.0),
            ],
        ),
        (
            "50 at 45 degrees",
            [
                (CarType::SEDAN, [5.0, 5.0], 135.0, 50.0),
                (CarType::CROSSOVER, [0.0, 0.0], -90.0, 0.0),
            ],
        ),
        (
            "80 at 30 degrees",
            [
                (CarType::SEDAN, [4.0, 6.0], 120.0, 80.0),
                (CarType::CROSSOVER, [0.0, 0.0], -90.0, 0.0),
            ],
        ),
    ];
}
