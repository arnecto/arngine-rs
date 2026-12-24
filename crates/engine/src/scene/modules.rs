//! Several systems of one world as one: what moves in a scene with more than one module.

use rapier3d::prelude::{ContactModificationContext, PairFilterContext, PhysicsHooks, SolverFlags};

use crate::hash::Fnv1a64;
use crate::world::{System, World};

/// The systems of a scene's modules, in the order of the modules. The step and the hash go
/// through them in that order, with one hasher, so that one system alone gives exactly the
/// bits it gives without this. The order is part of a run.
#[derive(Default)]
pub(super) struct Modules(Vec<Box<dyn System + Sync>>);

impl System for Modules {
    fn before_step(&mut self, world: &mut World) {
        for module in &mut self.0 {
            module.before_step(world);
        }
    }

    fn contact_hooks(&self) -> &dyn PhysicsHooks {
        self
    }

    fn after_step(&mut self, world: &mut World) {
        for module in &mut self.0 {
            module.after_step(world);
        }
    }

    fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
        for module in &self.0 {
            module.hash(world, hasher);
        }
    }
}

/// Joins the hooks of the modules; it switches none on. A module is asked about every hooked
/// pair, so it must leave alone colliders that are not its own.
impl PhysicsHooks for Modules {
    /// The flags that all modules give; `None` if any of them refuses the pair.
    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        let mut answers = self
            .0
            .iter()
            .map(|module| module.contact_hooks().filter_contact_pair(context));
        let first = answers.next().unwrap_or(Some(SolverFlags::default()))?;
        answers.try_fold(first, |all, answer| answer.map(|flags| all & flags))
    }

    fn filter_intersection_pair(&self, context: &PairFilterContext) -> bool {
        self.0
            .iter()
            .all(|module| module.contact_hooks().filter_intersection_pair(context))
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        for module in &self.0 {
            module.contact_hooks().modify_solver_contacts(context);
        }
    }
}

#[cfg(test)]
mod tests {
    use rapier3d::prelude::{ActiveHooks, ColliderBuilder, ColliderHandle, RigidBodyBuilder};
    use rapier3d::prelude::{RigidBodyHandle, Vector};

    use super::*;
    use crate::scene::{GROUND, GROUND_CENTRE};

    /// A ball that falls on the ground. Its hooks, which it switches on, make its contacts
    /// lift it off the ground, or refuse every contact of it.
    struct Ball {
        body: RigidBodyHandle,
        collider: ColliderHandle,
        refuses: bool,
    }

    impl Ball {
        fn new(world: &mut World, x: f32, refuses: bool) -> Self {
            let body = RigidBodyBuilder::dynamic()
                .translation(Vector::new(x, 2.0, 0.0))
                .can_sleep(false);
            let hooks = ActiveHooks::FILTER_CONTACT_PAIRS | ActiveHooks::MODIFY_SOLVER_CONTACTS;
            let (body, collider) = world
                .physics
                .insert(body, ColliderBuilder::ball(0.5).active_hooks(hooks));
            Self {
                body,
                collider,
                refuses,
            }
        }

        fn is_mine(&self, first: ColliderHandle, second: ColliderHandle) -> bool {
            first == self.collider || second == self.collider
        }

        fn height(&self, world: &World) -> f32 {
            world.physics.bodies[self.body].translation().y
        }
    }

    impl System for Ball {
        fn before_step(&mut self, _world: &mut World) {}

        fn contact_hooks(&self) -> &dyn PhysicsHooks {
            self
        }

        fn after_step(&mut self, _world: &mut World) {}

        fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
            for value in world.physics.bodies[self.body].translation().to_array() {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
    }

    impl PhysicsHooks for Ball {
        fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
            let refused = self.refuses && self.is_mine(context.collider1, context.collider2);
            (!refused).then_some(SolverFlags::default())
        }

        fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
            if !self.is_mine(context.collider1, context.collider2) {
                return;
            }
            if let Some(contact) = context.rigid_mut() {
                // As if it were deeper in, so that it rests higher.
                for point in contact.solver_contacts.iter_mut() {
                    point.dist -= 0.2;
                }
            }
        }
    }

    fn world() -> World {
        World::new(GROUND, GROUND_CENTRE)
    }

    /// The hash of `system` after two seconds in `world`, and the world.
    fn run(mut world: World, system: &mut dyn System) -> (u64, World) {
        for _ in 0..120 {
            world.step(system);
        }
        (world.state_hash(system), world)
    }

    /// The hash of two balls after two seconds.
    fn two_balls() -> u64 {
        let mut world = world();
        let modules: Vec<Box<dyn System + Sync>> = vec![
            Box::new(Ball::new(&mut world, 0.0, false)),
            Box::new(Ball::new(&mut world, 5.0, false)),
        ];
        run(world, &mut Modules(modules)).0
    }

    #[test]
    fn two_systems_of_bodies_hash_the_same_twice() {
        assert_eq!(two_balls(), two_balls());
    }

    #[test]
    fn one_system_has_the_bits_it_has_alone_with_hooks_on() {
        let mut first = world();
        let mut ball = Ball::new(&mut first, 0.0, false);
        let (alone, first) = run(first, &mut ball);
        // The hooks were asked: without them the ball would rest at its radius, half a metre.
        assert!(ball.height(&first) > 0.52, "{}", ball.height(&first));
        let mut second = world();
        let ball = Ball::new(&mut second, 0.0, false);
        let (joined, _) = run(second, &mut Modules(vec![Box::new(ball)]));
        assert_eq!(joined, alone);
    }

    /// Each hooked pair goes to every module, and one refusal is enough.
    #[test]
    fn a_pair_that_any_module_refuses_does_not_touch() {
        for refusing in [None, Some(0), Some(1)] {
            let mut world = world();
            let balls = [0.0, 5.0].map(|x| Ball::new(&mut world, x, false));
            let low = Ball::new(&mut world, 10.0, false);
            let collider = low.collider;
            // Two more that only answer: one of them may refuse the third ball.
            let judges: Vec<Box<dyn System + Sync>> = (0..2)
                .map(|i| {
                    let judge = Ball {
                        body: balls[i].body,
                        collider,
                        refuses: refusing == Some(i),
                    };
                    Box::new(judge) as Box<dyn System + Sync>
                })
                .collect();
            let (_, world) = run(world, &mut Modules(judges));
            let height = low.height(&world);
            assert_eq!(height < 0.0, refusing.is_some(), "{refusing:?} {height}");
        }
    }
}
