//! What a module adds to a `Scene` (`SceneModule`), and the modules of a scene as the one
//! system that its world is stepped with.

use std::any::Any;

use glam::Vec3;
use rapier3d::prelude::{ContactModificationContext, PairFilterContext, PhysicsHooks, SolverFlags};

use super::SceneObject;
use crate::base::Pose;
use crate::game::ModuleEvent;
use crate::hash::Fnv1a64;
use crate::level::Level;
use crate::object::Catalog;
use crate::world::{ObjectId, System, World};

/// Things of its own kinds in a `Scene`, which move them. The scene owns the layout, the
/// plain data that says which there are and where; the module makes the bodies of the
/// world from it. Its `System` is its part of each step and of the hash.
///
/// Nothing here may need a renderer. `objects` is always the module's part of the layout:
/// the objects of its kinds, in their order, within the limits of their groups and of
/// their properties, with the kinds of the scene's joined catalog (compare them by name).
///
/// A system is asked about every hooked contact pair, so it leaves alone what is not its
/// own.
pub trait SceneModule: System + Any + Sync {
    /// Its own groups and kinds only; the engine joins them with the others'.
    fn catalog(&self) -> &'static Catalog;

    /// The scene until a level is loaded; only its objects are used.
    fn start(&self) -> Option<Level> {
        None
    }

    /// Makes its part of a fresh world. What moves stands as the layout says, at rest.
    fn build(&mut self, world: &mut World, objects: &[SceneObject]);

    /// Changes its part of the world to `objects` (edit, undo): what stays keeps its state.
    /// It compares with the objects that it had before.
    fn change(&mut self, world: &mut World, objects: &[SceneObject]);

    /// Puts an object there at rest; the layout is not told.
    fn put(&mut self, world: &mut World, id: ObjectId, pose: Pose);

    /// Sets things in motion, from where they are (Enter, a loaded level).
    fn begin(&mut self, _world: &mut World) {}

    /// The places of the boxes in `World::props` have moved.
    fn props_changed(&mut self) {}

    /// Where an object is now.
    fn pose(&self, world: &World, id: ObjectId) -> Option<Pose>;

    /// Gives `each` the objects that move, which are those that zones notice, in an order
    /// that is the same in every run, with the middle of each.
    fn movers(&self, world: &World, each: &mut dyn FnMut(ObjectId, Vec3));

    /// Gives `each` what happened in the last step, in its order.
    fn events(&self, _each: &mut dyn FnMut(ModuleEvent)) {}

    /// What the camera follows by itself.
    fn subject(&self) -> Option<ObjectId> {
        None
    }
}

/// The systems of a scene's modules, in the order of the modules. The step and the hash go
/// through them in that order, with one hasher, so that one system alone gives exactly the
/// bits it gives without this. The order is part of a run.
#[derive(Default)]
pub(super) struct Modules(pub(super) Vec<Box<dyn SceneModule>>);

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

    impl SceneModule for Ball {
        fn catalog(&self) -> &'static Catalog {
            &crate::obstacle::CATALOG
        }

        fn build(&mut self, _world: &mut World, _objects: &[SceneObject]) {}

        fn change(&mut self, _world: &mut World, _objects: &[SceneObject]) {}

        fn put(&mut self, _world: &mut World, _id: ObjectId, _pose: Pose) {}

        fn pose(&self, _world: &World, _id: ObjectId) -> Option<Pose> {
            None
        }

        fn movers(&self, _world: &World, _each: &mut dyn FnMut(ObjectId, Vec3)) {}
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
        let modules: Vec<Box<dyn SceneModule>> = vec![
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
            let judges: Vec<Box<dyn SceneModule>> = (0..2)
                .map(|i| {
                    let judge = Ball {
                        body: balls[i].body,
                        collider,
                        refuses: refusing == Some(i),
                    };
                    Box::new(judge) as Box<dyn SceneModule>
                })
                .collect();
            let (_, world) = run(world, &mut Modules(judges));
            let height = low.height(&world);
            assert_eq!(height < 0.0, refusing.is_some(), "{refusing:?} {height}");
        }
    }
}
