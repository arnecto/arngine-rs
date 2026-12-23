//! Detachable parts of the car (spec section 3.12, step 4): bumpers, hood, four doors and
//! the boot lid (the generated body has the first five only).
//! An attached part is nothing but its triangles of the body surface. When the body is
//! dented enough near it, it becomes a rigid body hanging on a hinge; dented or strained
//! further, the hinge is removed and it is a free body. A hanging part collides with
//! nothing (its hinge limits keep it off the ground; against a wall the stiff hinge would
//! hold up the whole car). A free part collides with the static scene and with the car's
//! wheels (so a fallen bumper does not lie inside a tyre), not with the car's body or with
//! other parts.
//!
//! Thresholds and masses are data (`car_params`). Car frame: +x forward, +y up, +z right.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    ColliderBuilder, Group, ImpulseJointHandle, InteractionGroups, InteractionTestMode, MotorModel,
    PhysicsWorld, RevoluteJointBuilder, RigidBodyBuilder, RigidBodyHandle,
    Rotation as RapierRotation, SharedShape,
};

use crate::car::{Pose, from_rapier, to_rapier, to_rapier_rotation};
use crate::car_body::{PART_COUNT, PartKind, Surface};
use crate::car_params::{PartParams, PartsParams};
use crate::lattice::Lattice;

/// Collision membership of the static scene boxes, besides the default group.
pub const SCENE_GROUP: Group = Group::GROUP_3;
/// Collision membership of free parts.
pub const PART_GROUP: Group = Group::GROUP_2;
/// Collision membership of the car's wheel shapes, which only free parts meet.
pub const WHEEL_GROUP: Group = Group::GROUP_4;

/// Speed given to a part as it breaks off: away from the car and upwards, in m/s.
const KICK_OUT: f32 = 1.0;
const KICK_UP: f32 = 0.8;
/// A hit from the front shortens the hood and buckles it, but leaves it on its hinge:
/// only movement along the car beyond this (m) counts towards losing it.
const HOOD_SHORTENS_BY: f32 = 0.9;
/// A door that another car has pressed in jams in its opening: it does not swing open, and
/// comes off only when dented this many times deeper than otherwise.
const JAMMED_HOLDS: f32 = 1.5;
/// A part with more points than this gets its collision shape from the outermost ones.
const MAX_HULL_MEMBERS: usize = 128;

fn spec_of(params: &PartsParams, kind: PartKind) -> PartParams {
    match kind {
        PartKind::FrontBumper | PartKind::RearBumper => params.bumpers,
        PartKind::Hood => params.hood,
        PartKind::LeftDoor | PartKind::RightDoor => params.doors,
        PartKind::LeftRearDoor | PartKind::RightRearDoor => params.rear_doors,
        PartKind::Trunk => params.trunk,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartState {
    Attached,
    /// Hanging on its hinge.
    Loose,
    Off,
}

/// A hinge between the car and a loose part; anchors in the frames of the two bodies.
struct Hinge {
    joint: ImpulseJointHandle,
    on_car: Vec3,
    on_part: Vec3,
}

pub struct Part {
    kind: PartKind,
    state: PartState,
    body: Option<RigidBodyHandle>,
    hinge: Option<Hinge>,
    /// All body points as they were when the part came loose, about its own centre.
    points: Vec<Vec3>,
    /// The same as they are drawn, with the whole-body bending.
    drawn: Vec<Vec3>,
    /// The lattice version and state `drawn` was made for.
    drawn_for: (u64, PartState),
}

impl Part {
    pub fn kind(&self) -> PartKind {
        self.kind
    }

    pub fn state(&self) -> PartState {
        self.state
    }

    /// Positions of the surface points in the part's frame; empty while attached.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// The points to draw, in the part's frame: `points` with the bending of the body.
    pub fn drawn(&self) -> &[Vec3] {
        &self.drawn
    }

    /// The lattice version and state `drawn` was made for, for drawing it.
    pub(crate) fn drawn_for(&self) -> (u64, PartState) {
        self.drawn_for
    }

    /// The rigid body of a loose or free part.
    pub(crate) fn body(&self) -> Option<RigidBodyHandle> {
        self.body
    }

    /// World pose of a loose or free part.
    pub fn pose(&self, world: &PhysicsWorld) -> Option<Pose> {
        self.body.map(|handle| {
            let body = &world.bodies[handle];
            Pose {
                position: from_rapier(body.translation()),
                rotation: Quat::from_array(body.rotation().to_array()),
            }
        })
    }
}

/// The parts of one car, in `PartKind::ALL` order.
pub struct Parts {
    parts: [Part; PART_COUNT],
    /// Surface point indices of each part.
    members: [Vec<usize>; PART_COUNT],
    /// Doors that jam in their openings (`jam`), a bit for each part.
    jammed: u8,
    /// Counts the changes of any part's drawn points.
    version: u64,
}

impl Parts {
    pub fn new(surface: &Surface) -> Self {
        let members = PartKind::ALL.map(|kind| {
            let mut used = vec![false; surface.points.len()];
            for (triangle, part) in surface.triangles() {
                if part == Some(kind) {
                    for index in triangle {
                        used[index as usize] = true;
                    }
                }
            }
            (0..used.len()).filter(|&i| used[i]).collect()
        });
        Self {
            parts: PartKind::ALL.map(|kind| Part {
                kind,
                state: PartState::Attached,
                body: None,
                hinge: None,
                points: Vec::new(),
                drawn: Vec::new(),
                drawn_for: (0, PartState::Attached),
            }),
            members,
            jammed: 0,
            version: 0,
        }
    }

    pub fn all(&self) -> &[Part; PART_COUNT] {
        &self.parts
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Brings the drawn points up to date. A hanging part bends on with the car it hangs
    /// on. A part that comes off keeps the bent shape it has then, without its mean
    /// movement, and its collision shape takes it too.
    pub fn bend(&mut self, world: &mut PhysicsWorld, lattice: &Lattice, rest: &[Vec3]) {
        for (part, members) in self.parts.iter_mut().zip(&self.members) {
            let now = (lattice.version(), part.state);
            let done = match part.state {
                PartState::Attached => true,
                PartState::Loose => part.drawn_for == now,
                PartState::Off => part.drawn_for.1 == PartState::Off,
            };
            if done {
                continue;
            }
            part.drawn_for = now;
            let offsets = || members.iter().map(|&i| lattice.offset(rest[i]));
            let mean = if part.state == PartState::Off {
                offsets().sum::<Vec3>() / members.len().max(1) as f32
            } else {
                Vec3::ZERO
            };
            lattice.bend(&part.points, rest, &mut part.drawn);
            for point in &mut part.drawn {
                *point -= mean;
            }
            if part.state == PartState::Off && lattice.version() > 0 {
                reshape(world, part, members);
            }
            self.version += 1;
        }
    }

    /// The bodies of the hanging parts, for tests that move the car.
    #[cfg(test)]
    pub fn hanging_bodies(&self) -> impl Iterator<Item = RigidBodyHandle> + '_ {
        self.parts
            .iter()
            .filter(|p| p.state == PartState::Loose)
            .filter_map(|p| p.body)
    }

    /// Surface point indices of the part of kind `kind`, for tests.
    #[cfg(test)]
    pub fn members(&self, kind: PartKind) -> &[usize] {
        &self.members[kind as usize]
    }

    /// Carries the hanging parts along when the car is moved from `old` to `new`, so
    /// that their hinges are not torn apart. Parts that are off stay where they are.
    pub fn move_hanging(&self, world: &mut PhysicsWorld, old: Pose, new: Pose) {
        let turn = new.rotation * old.rotation.inverse();
        for part in &self.parts {
            let (PartState::Loose, Some(handle)) = (part.state, part.body) else {
                continue;
            };
            let body = &mut world.bodies[handle];
            let offset = from_rapier(body.translation()) - old.position;
            let rotation = turn * Quat::from_array(body.rotation().to_array());
            body.set_translation(to_rapier(new.position + turn * offset), true);
            body.set_rotation(to_rapier_rotation(rotation.normalize()), true);
            body.set_linvel(Default::default(), true);
            body.set_angvel(Default::default(), true);
        }
    }

    /// Another car is pressed into one side of the car (`right` or left): the doors there
    /// that are still attached jam (`JAMMED_HOLDS`), and stay so.
    pub fn jam(&mut self, right: bool) {
        let doors = if right {
            [PartKind::RightDoor, PartKind::RightRearDoor]
        } else {
            [PartKind::LeftDoor, PartKind::LeftRearDoor]
        };
        for kind in doors {
            self.jammed |= 1 << kind as u8;
        }
    }

    /// Loosens and breaks off parts after the body was dented. `dented` and `rest` are the
    /// dented (without the hood's buckling) and undamaged positions of `surface.points`.
    /// Every change of state is passed to `changed`.
    pub fn damage(
        &mut self,
        world: &mut PhysicsWorld,
        car: RigidBodyHandle,
        surface: &Surface,
        (dented, rest): (&[Vec3], &[Vec3]),
        params: &PartsParams,
        mut changed: impl FnMut(PartKind, PartState),
    ) {
        for (part, members) in self.parts.iter_mut().zip(&self.members) {
            if part.state == PartState::Off {
                continue;
            }
            let strain = members
                .iter()
                .map(|&i| strain_of(part.kind, dented[i] - rest[i]))
                .fold(0.0, f32::max);
            let spec = spec_of(params, part.kind);
            let jammed =
                part.state == PartState::Attached && self.jammed & (1 << part.kind as u8) != 0;
            if jammed && strain <= spec.break_off_m * JAMMED_HOLDS {
                continue;
            }
            if strain > spec.break_off_m {
                if part.state == PartState::Attached {
                    create_body(part, members, world, car, surface, spec.mass_kg);
                }
                break_off(part, world);
                changed(part.kind, part.state);
            } else if strain > spec.loosen_m && part.state == PartState::Attached {
                create_body(part, members, world, car, surface, spec.mass_kg);
                attach_hinge(part, members, world, car, surface, rest);
                changed(part.kind, part.state);
            }
        }
    }

    /// Breaks off hanging parts whose hinge was pulled apart by the last step.
    pub fn check_hinges(
        &mut self,
        world: &mut PhysicsWorld,
        car: RigidBodyHandle,
        params: &PartsParams,
        mut changed: impl FnMut(PartKind, PartState),
    ) {
        for part in &mut self.parts {
            let (Some(hinge), Some(handle)) = (&part.hinge, part.body) else {
                continue;
            };
            let at = |body: RigidBodyHandle, local: Vec3| {
                let body = &world.bodies[body];
                from_rapier(body.translation())
                    + Quat::from_array(body.rotation().to_array()) * local
            };
            if at(car, hinge.on_car).distance(at(handle, hinge.on_part))
                > params.hinge_break_stretch_m
            {
                break_off(part, world);
                changed(part.kind, part.state);
            }
        }
    }

    /// State and motion of every part, for the hash.
    pub fn state<'a>(&'a self, world: &'a PhysicsWorld) -> impl Iterator<Item = f32> + 'a {
        self.parts.iter().flat_map(move |part| {
            let mut values = [0.0; 14];
            values[0] = f32::from(part.state as u8);
            if let Some(handle) = part.body {
                let body = &world.bodies[handle];
                values[1..4].copy_from_slice(&body.translation().to_array());
                values[4..8].copy_from_slice(&body.rotation().to_array());
                values[8..11].copy_from_slice(&body.linvel().to_array());
                values[11..14].copy_from_slice(&body.angvel().to_array());
            }
            values
        })
    }
}

/// How much a point of a part moved by `by` pulls at its fixings.
fn strain_of(kind: PartKind, by: Vec3) -> f32 {
    if kind == PartKind::Hood {
        by.with_x(0.0).length().max(by.x.abs() - HOOD_SHORTENS_BY)
    } else {
        by.length()
    }
}

/// Mean of the given surface points.
fn centre_of(members: &[usize], surface: &Surface) -> Vec3 {
    members.iter().map(|&i| surface.points[i]).sum::<Vec3>() / members.len().max(1) as f32
}

/// The points of `members` that a collision shape needs: all of a coarse part, else the
/// outermost one in each of 26 directions, so a finely divided part stays cheap to collide.
fn outline(members: &[usize], points: &[Vec3]) -> Vec<usize> {
    if members.len() <= MAX_HULL_MEMBERS {
        return members.to_vec();
    }
    let mut kept = Vec::with_capacity(26);
    for direction in 0..27 {
        let axis = |power: i32| (direction / power % 3) as f32 - 1.0;
        let direction = Vec3::new(axis(1), axis(3), axis(9));
        if direction == Vec3::ZERO {
            continue;
        }
        let reach = |i: usize| points[i].dot(direction);
        let far = members.iter().copied();
        if let Some(far) = far.max_by(|&a, &b| reach(a).total_cmp(&reach(b))) {
            kept.push(far);
        }
    }
    kept.sort_unstable();
    kept.dedup();
    kept
}

/// The collision shape of a part whose points (in its frame) are `points`.
fn shape_of(kind: PartKind, members: &[usize], points: &[Vec3]) -> SharedShape {
    // The outer points and the same ones sunk in: a slab that is never flat.
    let hull: Vec<_> = outline(members, points)
        .into_iter()
        .flat_map(|i| {
            let p = points[i];
            [to_rapier(p), to_rapier(p + kind.inward())]
        })
        .collect();
    SharedShape::convex_hull(&hull).unwrap_or_else(|| {
        let half = members
            .iter()
            .map(|&i| points[i].abs())
            .fold(Vec3::splat(0.05), Vec3::max);
        SharedShape::cuboid(half.x, half.y, half.z)
    })
}

/// Gives a part that is off the collision shape of its drawn points.
fn reshape(world: &mut PhysicsWorld, part: &Part, members: &[usize]) {
    let Some(body) = part.body.and_then(|handle| world.bodies.get(handle)) else {
        return;
    };
    let shape = shape_of(part.kind, members, &part.drawn);
    for &collider in body.colliders() {
        if let Some(collider) = world.colliders.get_mut(collider) {
            collider.set_shape(shape.clone());
        }
    }
}

/// Turns an attached part into a rigid body where it is, moving with the car.
fn create_body(
    part: &mut Part,
    members: &[usize],
    world: &mut PhysicsWorld,
    car: RigidBodyHandle,
    surface: &Surface,
    mass: f32,
) {
    let centre = centre_of(members, surface);
    part.points = surface.points.iter().map(|&p| p - centre).collect();
    part.drawn.clone_from(&part.points);
    let shape = shape_of(part.kind, members, &part.points);

    let car_body = &world.bodies[car];
    let rotation = *car_body.rotation();
    let position =
        from_rapier(car_body.translation()) + Quat::from_array(rotation.to_array()) * centre;
    let mut body = RigidBodyBuilder::dynamic()
        .translation(to_rapier(position))
        .linvel(car_body.velocity_at_point(to_rapier(position)))
        .angvel(car_body.angvel())
        .linear_damping(0.2)
        .angular_damping(0.8)
        .build();
    body.set_rotation(RapierRotation::from_array(rotation.to_array()), false);
    let collider = ColliderBuilder::new(shape)
        .mass(mass)
        .friction(0.7)
        .restitution(0.0)
        .collision_groups(InteractionGroups::none());
    part.body = Some(world.insert(body, collider).0);
    part.state = PartState::Loose;
}

/// Hinges a new part body to the car: the hood at its rear edge, a door and the boot lid at
/// their front edge, a bumper at the end away from the hit.
fn attach_hinge(
    part: &mut Part,
    members: &[usize],
    world: &mut PhysicsWorld,
    car: RigidBodyHandle,
    surface: &Surface,
    rest: &[Vec3],
) {
    let Some(handle) = part.body else {
        return;
    };
    // +1 if the right end of a bumper stays on, -1 if the left one does.
    let weighted: f32 = members
        .iter()
        .map(|&i| surface.points[i].distance(rest[i]) * rest[i].z)
        .sum();
    let side: f32 = if weighted > 0.0 { -1.0 } else { 1.0 };
    let on_edge = |p: Vec3| match part.kind {
        PartKind::FrontBumper | PartKind::RearBumper => p.z * side > 0.7,
        PartKind::Hood => p.x < 0.8,
        PartKind::LeftDoor | PartKind::RightDoor => p.x > 0.7,
        // Only a body with hinge points has these.
        PartKind::LeftRearDoor | PartKind::RightRearDoor | PartKind::Trunk => false,
    };
    let (sum, count) = members
        .iter()
        .filter(|&&i| on_edge(rest[i]))
        .fold((Vec3::ZERO, 0_u16), |(sum, count), &i| {
            (sum + surface.points[i], count + 1)
        });
    let on_car = match surface.hinges[part.kind as usize] {
        Some(hinge) => surface.points[hinge as usize],
        None => sum / f32::from(count.max(1)),
    };
    let on_part = on_car - centre_of(members, surface);

    // Hinge axis, angle limits, and the spring (target, stiffness, damping) that keeps the
    // part visibly ajar.
    let (axis, limits, spring): (Vec3, [f32; 2], Option<[f32; 3]>) = match part.kind {
        // The free end drops, but not to the ground.
        PartKind::FrontBumper | PartKind::RearBumper => {
            let drop = -side * 0.18;
            (Vec3::X, [drop.min(0.0), drop.max(0.0)], None)
        }
        PartKind::Hood => (Vec3::Z, [0.08, 0.9], Some([0.8, 150.0, 8.0])),
        PartKind::LeftDoor | PartKind::LeftRearDoor => {
            (Vec3::Y, [-1.1, -0.06], Some([-0.5, 25.0, 4.0]))
        }
        PartKind::RightDoor | PartKind::RightRearDoor => {
            (Vec3::Y, [0.06, 1.1], Some([0.5, 25.0, 4.0]))
        }
        // Hinged ahead of its weight, so it opens the other way round from the hood.
        PartKind::Trunk => (Vec3::Z, [-0.9, -0.08], Some([-0.8, 150.0, 8.0])),
    };
    let mut joint = RevoluteJointBuilder::new(to_rapier(axis))
        .local_anchor1(to_rapier(on_car))
        .local_anchor2(to_rapier(on_part))
        .contacts_enabled(false)
        .limits(limits);
    if let Some([target, stiffness, damping]) = spring {
        joint = joint
            .motor_model(MotorModel::ForceBased)
            .motor_position(target, stiffness, damping);
    }
    part.hinge = Some(Hinge {
        joint: world.insert_impulse_joint(car, handle, joint),
        on_car,
        on_part,
    });
}

fn break_off(part: &mut Part, world: &mut PhysicsWorld) {
    if let Some(hinge) = part.hinge.take() {
        world.remove_impulse_joint(hinge.joint);
    }
    part.state = PartState::Off;
    let Some(handle) = part.body else {
        return;
    };
    for &collider in world.bodies[handle].colliders() {
        if let Some(collider) = world.colliders.get_mut(collider) {
            collider.set_collision_groups(InteractionGroups::new(
                PART_GROUP,
                SCENE_GROUP | WHEEL_GROUP,
                InteractionTestMode::And,
            ));
        }
    }
    let Some(body) = world.bodies.get_mut(handle) else {
        return;
    };
    let rotation = Quat::from_array(body.rotation().to_array());
    let kick = rotation * -part.kind.inward().normalize() * KICK_OUT + Vec3::Y * KICK_UP;
    body.set_linvel(body.linvel() + to_rapier(kick), true);
    body.enable_ccd(true);
}
