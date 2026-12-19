//! Rigid-body sphere physics through rapier3d (spec section 3.11, "Milestone 2 spec: physics").
//!
//! Like `sim`, this module has no window, GPU or wall-clock dependency, so it runs headless.
//! The ECS stays the source of truth for rendering and for the state hash: after every step
//! the body positions and velocities are written back into the `Position` and `Velocity`
//! components. rapier's internal storage order never reaches the hash, because the hash
//! sorts by `SpawnIndex`.
//!
//! rapier3d 0.36 uses its own `glam` (0.33, through `glamx`), which is a different crate
//! version from ours (0.34). Values cross the boundary as `[f32; 3]` arrays.

use glam::Vec3;
use hecs::{Entity, World};
use rapier3d::prelude::{
    CoefficientCombineRule, ColliderBuilder, IntegrationParameters, PhysicsWorld, RigidBodyBuilder,
    RigidBodyHandle, Vector as RapierVec3,
};

use crate::sim::{DT, HALF_EXTENT, Position, Scale, SpawnIndex, Velocity};

/// Half-thickness of each static wall slab. The inner face of a wall lies exactly on
/// `±HALF_EXTENT`; the slab extends outwards from there. A thick slab gives deep overlaps
/// a clear outward normal and makes tunnelling through the wall impossible at these speeds.
pub const WALL_HALF_THICKNESS: f32 = 5.0;

/// Integration parameters used for every physics world, set explicitly so that a rapier
/// upgrade that changes its defaults does not silently change the simulation.
pub fn integration_parameters() -> IntegrationParameters {
    IntegrationParameters {
        dt: DT,
        num_solver_iterations: 4,
        num_internal_pgs_iterations: 1,
        num_internal_stabilization_iterations: 1,
        warmstart_coefficient: 1.0,
        length_unit: 1.0,
        normalized_allowed_linear_error: 0.005,
        normalized_max_corrective_velocity: 3.0,
        normalized_prediction_distance: 0.02,
        normalized_max_linear_velocity: 400.0,
        // CCD is not needed: the fastest initial body moves about 0.14 per step, far less
        // than the smallest radius (0.5) and the wall thickness. `0` switches all CCD off.
        max_ccd_substeps: 0,
        ..IntegrationParameters::default()
    }
}

fn to_rapier(v: Vec3) -> RapierVec3 {
    RapierVec3::from_array(v.to_array())
}

fn from_rapier(v: RapierVec3) -> Vec3 {
    Vec3::from_array(v.to_array())
}

/// The rapier world plus the mapping from ECS entities to bodies, in spawn order.
pub struct Physics {
    world: PhysicsWorld,
    /// One entry per simulated entity, sorted by `SpawnIndex`. Write-back walks this list,
    /// so the order of rapier's body set never matters.
    bodies: Vec<(Entity, RigidBodyHandle)>,
}

impl Physics {
    /// Builds the walls and one dynamic ball per entity that has a position, velocity and
    /// scale. Bodies are inserted in spawn order, so the rapier state is a pure function of
    /// the ECS state.
    pub fn new(ecs: &World) -> Self {
        let mut world = PhysicsWorld {
            gravity: RapierVec3::ZERO,
            integration_parameters: integration_parameters(),
            ..PhysicsWorld::default()
        };
        add_walls(&mut world);

        let mut entities: Vec<(SpawnIndex, Entity, Vec3, Vec3, f32)> = ecs
            .query::<(Entity, &SpawnIndex, &Position, &Velocity, &Scale)>()
            .iter()
            .map(|(entity, index, position, velocity, scale)| {
                (*index, entity, position.0, velocity.0, scale.0)
            })
            .collect();
        entities.sort_unstable_by_key(|(index, ..)| *index);

        let mut bodies = Vec::with_capacity(entities.len());
        for (_, entity, position, velocity, radius) in entities {
            let body = RigidBodyBuilder::dynamic()
                .translation(to_rapier(position))
                .linvel(to_rapier(velocity))
                .linear_damping(0.0)
                .angular_damping(0.0)
                .can_sleep(false);
            let collider = ColliderBuilder::ball(radius)
                .density(1.0)
                .restitution(1.0)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .friction(0.0)
                .friction_combine_rule(CoefficientCombineRule::Min);
            let (handle, _) = world.insert(body, collider);
            bodies.push((entity, handle));
        }
        Self { world, bodies }
    }

    /// Number of dynamic bodies (walls excluded).
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Runs one physics step of `DT` and writes positions and velocities back into the ECS.
    pub fn step(&mut self, ecs: &mut World) {
        self.world.step();
        for (entity, handle) in &self.bodies {
            let Some(body) = self.world.bodies.get(*handle) else {
                continue;
            };
            if let Ok((position, velocity)) =
                ecs.query_one_mut::<(&mut Position, &mut Velocity)>(*entity)
            {
                position.0 = from_rapier(body.translation());
                velocity.0 = from_rapier(body.linvel());
            }
        }
    }

    /// Number of bodies rapier disabled in the last step because their state went
    /// non-finite. Expected to stay zero.
    pub fn quarantined_bodies(&self) -> usize {
        self.world.quarantine().bodies().len()
    }
}

/// Six fixed cuboid slabs whose inner faces lie on the cube faces `±HALF_EXTENT`.
/// The slabs are long enough to overlap at the edges, so no corner gap exists.
fn add_walls(world: &mut PhysicsWorld) {
    let t = WALL_HALF_THICKNESS;
    let long = HALF_EXTENT + 2.0 * t;
    let offset = HALF_EXTENT + t;
    for axis in 0..3 {
        let mut half = [long; 3];
        half[axis] = t;
        for sign in [-1.0_f32, 1.0] {
            let mut centre = [0.0_f32; 3];
            centre[axis] = sign * offset;
            let body = RigidBodyBuilder::fixed().translation(RapierVec3::from_array(centre));
            let collider = ColliderBuilder::cuboid(half[0], half[1], half[2])
                .restitution(1.0)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .friction(0.0)
                .friction_combine_rule(CoefficientCombineRule::Min);
            world.insert(body, collider);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Simulation;

    /// A world with the given balls (position, velocity, radius) in spawn order.
    fn world_with(balls: &[(Vec3, Vec3, f32)]) -> World {
        let mut world = World::new();
        for (index, (position, velocity, radius)) in balls.iter().enumerate() {
            world.spawn((
                SpawnIndex(u32::try_from(index).expect("small test")),
                Position(*position),
                Velocity(*velocity),
                Scale(*radius),
            ));
        }
        world
    }

    fn state(world: &mut World) -> Vec<(SpawnIndex, Vec3, Vec3)> {
        let mut out: Vec<_> = world
            .query_mut::<(&SpawnIndex, &Position, &Velocity)>()
            .into_iter()
            .map(|(i, p, v)| (*i, p.0, v.0))
            .collect();
        out.sort_unstable_by_key(|(i, ..)| *i);
        out
    }

    #[test]
    fn ball_surface_stops_at_wall_and_bounces() {
        let mut world = world_with(&[(Vec3::new(45.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0), 1.0)]);
        let mut physics = Physics::new(&world);
        let mut max_x = f32::MIN;
        for _ in 0..120 {
            physics.step(&mut world);
            max_x = max_x.max(state(&mut world)[0].1.x);
        }
        let (_, position, velocity) = state(&mut world)[0];
        // The surface (centre + radius) reaches the wall at 50, the centre does not.
        assert!(max_x <= HALF_EXTENT - 1.0 + 0.01, "max centre x {max_x}");
        assert!(max_x >= HALF_EXTENT - 1.0 - 0.2, "max centre x {max_x}");
        assert!((velocity.x + 6.0).abs() < 1e-3, "velocity {velocity}");
        assert!(position.x < 45.0);
    }

    #[test]
    fn equal_balls_exchange_velocities_head_on() {
        let mut world = world_with(&[
            (Vec3::new(-3.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), 1.0),
            (Vec3::new(3.0, 0.0, 0.0), Vec3::new(-2.0, 0.0, 0.0), 1.0),
        ]);
        let mut physics = Physics::new(&world);
        for _ in 0..90 {
            physics.step(&mut world);
        }
        let balls = state(&mut world);
        assert!(
            (balls[0].2.x + 2.0).abs() < 1e-3,
            "left ball {}",
            balls[0].2
        );
        assert!(
            (balls[1].2.x - 2.0).abs() < 1e-3,
            "right ball {}",
            balls[1].2
        );
        assert!(balls[0].1.x < balls[1].1.x - 2.0);
    }

    fn run(entities: u32, ticks: u64) -> Simulation {
        let mut sim = Simulation::with_physics(entities);
        for _ in 0..ticks {
            sim.step();
        }
        sim
    }

    #[test]
    fn physics_determinism_same_hash_twice() {
        assert_eq!(run(200, 300).state_hash(), run(200, 300).state_hash());
    }

    /// Regression value recorded on Linux (x86_64), not a cross-platform reference.
    #[test]
    fn physics_hash_300_ticks_200_entities_linux_regression() {
        assert_eq!(
            run(200, 300).state_hash(),
            HASH_PHYSICS_300_TICKS_200_ENTITIES
        );
    }

    /// After many ticks every centre is finite and inside the cube, and no sphere surface
    /// is more than `SURFACE_TOLERANCE` beyond a wall (contacts are soft, so a sphere
    /// pressed by neighbours can sink slightly into a wall).
    #[test]
    fn bodies_stay_finite_and_inside() {
        const SURFACE_TOLERANCE: f32 = 0.25;
        let mut sim = run(500, 2000);
        assert_eq!(sim.physics().map(Physics::quarantined_bodies), Some(0));
        let mut count = 0;
        for (p, v, s) in sim.world.query_mut::<(&Position, &Velocity, &Scale)>() {
            assert!(p.0.is_finite() && v.0.is_finite());
            let reach = p.0.abs().max_element();
            assert!(reach < HALF_EXTENT, "centre outside: {}", p.0);
            assert!(
                reach + s.0 <= HALF_EXTENT + SURFACE_TOLERANCE,
                "surface: {} r {}",
                p.0,
                s.0
            );
            count += 1;
        }
        assert_eq!(count, 500);
    }

    #[test]
    fn default_simulation_has_no_physics() {
        assert!(Simulation::new(10).physics().is_none());
        assert_eq!(
            Simulation::with_physics(10)
                .physics()
                .map(Physics::body_count),
            Some(10)
        );
    }

    const HASH_PHYSICS_300_TICKS_200_ENTITIES: u64 = 0x6b72_8108_1de7_08b2;
}
