//! What a module adds to a `Scene` (`SceneModule`), and the modules of a scene as the one
//! system that its world is stepped with.

use std::any::Any;
use std::time::{Duration, Instant};

use glam::Vec3;
use rapier3d::prelude::{
    ColliderHandle, ContactModificationContext, PairFilterContext, PhysicsHooks, SolverFlags,
};

use super::SceneObject;
use crate::base::Pose;
use crate::game::ModuleEvent;
use crate::gpu::Gpu;
use crate::hash::Fnv1a64;
use crate::hot_reload::{FileSet, WatchList};
use crate::input::{Binding, Input, KeyCode};
use crate::level::Level;
use crate::level::message::DataReport;
use crate::object::{Catalog, Value};
use crate::render::{FrameCost, RenderLayer, SceneRenderer};
use crate::world::{ObjectId, System, World};

/// The most modules a scene can have.
pub const MAX_MODULES: usize = 8;

/// What a module is told before a frame is drawn.
#[derive(Clone, Copy)]
pub struct LayerFrame<'a> {
    pub gpu: &'a Gpu,
    /// The object that the camera follows.
    pub followed: Option<ObjectId>,
    /// The objects to show as selected.
    pub highlight: &'a [ObjectId],
    /// The point the scene is about, on which the shadow maps are centred.
    pub focus: Vec3,
}

/// What a module is told after a frame was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameEnd {
    /// Length of the frame.
    pub seconds: f32,
    /// Whether the editor is open.
    pub editing: bool,
    /// Where the camera of the frame stood and what it looked at.
    pub eye: Vec3,
    pub target: Vec3,
}

/// Where a key was pressed.
#[derive(Clone, Copy, Debug)]
pub struct KeyContext {
    /// Whether the editor is open.
    pub editing: bool,
    pub repeat: bool,
    pub selected: Option<ObjectId>,
}

/// What a module wants done for a key that it has used; the layout is the scene's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Changes a property of an object. With `undo_step` the editor can take it back, as a
    /// step of its own.
    Set {
        id: ObjectId,
        property: &'static str,
        value: Value,
        undo_step: bool,
    },
    /// The module has done all there is to do.
    Done,
}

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

    /// The scene the program begins with, if that is another than `start`, which the
    /// editor brings back as the default one.
    fn first(&self) -> Option<Level> {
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

    /// The object that a collider of the module belongs to, for rays and contact events;
    /// `None` for one of no object and for those that are not the module's.
    fn object_of(&self, _world: &World, _collider: ColliderHandle) -> Option<ObjectId> {
        None
    }

    /// The linear and the angular velocity of an object; `None` for one without.
    fn velocity(&self, _world: &World, _id: ObjectId) -> Option<(Vec3, Vec3)> {
        None
    }

    /// Gives `each` what happened in the last step, in its order.
    fn events(&self, _each: &mut dyn FnMut(ModuleEvent)) {}

    /// What the camera follows by itself.
    fn subject(&self) -> Option<ObjectId> {
        None
    }

    // The window. None of this is called without one, except `before_frame`, `watch_list`,
    // `file_changed`, `report`, `bindings`, `drive`, `scripted`, `key`, `status` and
    // `take_measurements`.

    /// Makes what the module draws with, once the renderer exists. `measure` asks for the
    /// renderer's part of `take_measurements`. `load_shader` and `use_shader` follow.
    fn create_layer(
        &mut self,
        _world: &World,
        _renderer: &SceneRenderer,
        _measure: bool,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Builds its pipelines from the shader files as they are now, and keeps them aside;
    /// those in use stay.
    /// Whether there is what it takes to draw its part.
    fn ready(&self) -> bool {
        true
    }

    fn load_shader(&mut self, _renderer: &SceneRenderer) -> Result<(), String> {
        Ok(())
    }

    /// Puts the pipelines of the last `load_shader` to use. Called only if the engine's and
    /// every module's could be built.
    fn use_shader(&mut self) {}

    /// Once per frame, before it is drawn, with or without a window.
    fn before_frame(&mut self, _world: &mut World, _editing: bool) {}

    /// Brings what is drawn up to date; `false` skips the frame.
    fn prepare(&mut self, _world: &World, _frame: &LayerFrame) -> bool {
        true
    }

    /// What it draws.
    fn layer(&self) -> Option<&dyn RenderLayer> {
        None
    }

    /// The renderer and its shaders are ready, after `took`; called only if the program
    /// measures.
    fn renderer_created(&mut self, _took: Duration) {}

    /// What the frame that was just drawn took.
    fn drawn(&mut self, _cost: &FrameCost) {}

    /// After a frame, for what follows the picture, such as sounds.
    fn after_frame(&mut self, _world: &World, _frame: &FrameEnd) {}

    /// Its shader files and data files, which must not change while the program runs.
    fn watch_list(&self) -> WatchList {
        WatchList::default()
    }

    /// The file at `index` of its `watch_list().files` changed, first at `first_change`.
    fn file_changed(&mut self, _world: &mut World, _index: usize, _first_change: Instant) {}

    /// What became of its data files.
    fn report(&self) -> DataReport<'_> {
        DataReport::default()
    }

    /// The held actions it adds to those of the free camera.
    fn bindings(&self) -> &'static [Binding] {
        &[]
    }

    /// The input of the next step, in a program without a game.
    fn drive(&mut self, _input: &Input) {}

    /// The input of the step `tick` of a scripted run.
    fn scripted(&mut self, _tick: u64) {}

    /// A key was pressed, whoever uses it: not for repeats and not for R, which starts
    /// the scene again.
    fn key_pressed(&mut self, _key: KeyCode) {}

    /// A key that the editor does not use; `None` if the module does not use it either.
    fn key(&mut self, _key: KeyCode, _context: &KeyContext) -> Option<KeyAction> {
        None
    }

    /// What it adds to the status line, starting with a separator.
    fn status(&self, _editing: bool, _selected: Option<ObjectId>) -> String {
        String::new()
    }

    /// What it has measured, once the window has closed; its own type.
    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        None
    }
}

/// The systems of a scene's modules, in the order of the modules. The step and the hash go
/// through them in that order, with one hasher, so that one system alone gives exactly the
/// bits it gives without this. The order is part of a run.
#[derive(Default)]
pub(super) struct Modules(pub(super) Vec<Box<dyn SceneModule>>);

impl Modules {
    /// The shader files of the engine and of the modules, each once, and the data files of
    /// the modules, in their order.
    pub(super) fn watch_list(&self, engine_shader: &'static str) -> WatchList {
        let mut joined = WatchList {
            shaders: vec![engine_shader],
            files: Vec::new(),
        };
        for module in &self.0 {
            let list = module.watch_list();
            for shader in list.shaders {
                if !joined.shaders.contains(&shader) {
                    joined.shaders.push(shader);
                }
            }
            joined.files.extend(list.files);
        }
        joined
    }

    /// Tells each module which of its files are in `files`, a set of the joined list.
    pub(super) fn files_changed(
        &mut self,
        world: &mut World,
        files: FileSet,
        first_change: Instant,
    ) {
        let mut first = 0;
        for module in &mut self.0 {
            let count = module.watch_list().files.len();
            for index in 0..count {
                if files.contains(first + index) {
                    module.file_changed(world, index, first_change);
                }
            }
            first += count;
        }
    }

    /// `base` and then the actions of the modules. Leaked if a module has any.
    pub(super) fn bindings(&self, base: &'static [Binding]) -> &'static [Binding] {
        if self.0.iter().all(|module| module.bindings().is_empty()) {
            return base;
        }
        let added = self.0.iter().flat_map(|module| module.bindings());
        base.iter().chain(added).copied().collect::<Vec<_>>().leak()
    }

    #[cfg(any(test, feature = "editor"))]
    pub(super) fn status(&self, editing: bool, selected: Option<ObjectId>) -> String {
        let parts = self.0.iter();
        parts
            .map(|module| module.status(editing, selected))
            .collect()
    }
}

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

    /// A module with files and keys of its own, which notes what it is told.
    struct Listener {
        shader: &'static str,
        files: usize,
        told: std::sync::Arc<std::sync::Mutex<Vec<usize>>>,
    }

    impl System for Listener {
        fn before_step(&mut self, _world: &mut World) {}

        fn after_step(&mut self, _world: &mut World) {}

        fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
    }

    impl SceneModule for Listener {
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

        fn watch_list(&self) -> WatchList {
            WatchList {
                shaders: vec!["scene.wgsl", self.shader],
                files: vec![self.shader.into(); self.files],
            }
        }

        fn file_changed(&mut self, _world: &mut World, index: usize, _first_change: Instant) {
            self.told.lock().expect("no panic").push(index);
        }

        fn bindings(&self) -> &'static [Binding] {
            const HONK: &[Binding] = &[Binding::new("honk", &[KeyCode::KeyH])];
            HONK
        }

        fn status(&self, _editing: bool, _selected: Option<ObjectId>) -> String {
            format!(" | {}", self.shader)
        }
    }

    #[test]
    fn the_lists_are_joined_and_a_file_goes_to_its_module() {
        let told = [(); 2].map(|()| std::sync::Arc::<std::sync::Mutex<Vec<usize>>>::default());
        let listener = |shader, files, at: usize| -> Box<dyn SceneModule> {
            Box::new(Listener {
                shader,
                files,
                told: told[at].clone(),
            })
        };
        let mut modules = Modules(vec![listener("a.wgsl", 2, 0), listener("b.wgsl", 3, 1)]);
        let list = modules.watch_list("scene.wgsl");
        assert_eq!(list.shaders, ["scene.wgsl", "a.wgsl", "b.wgsl"]);
        assert_eq!(list.files.len(), 5);
        assert_eq!(list.files[2], std::path::PathBuf::from("b.wgsl"));
        for index in [1, 2, 4] {
            modules.files_changed(&mut world(), FileSet::one(index), Instant::now());
        }
        assert_eq!(*told[0].lock().expect("no panic"), [1]);
        assert_eq!(*told[1].lock().expect("no panic"), [0, 2]);
        const BASE: &[Binding] = &[Binding::new("up", &[KeyCode::Space])];
        let joined = modules.bindings(BASE);
        let names: Vec<_> = joined.iter().map(|binding| binding.action).collect();
        assert_eq!(names, ["up", "honk", "honk"]);
        assert_eq!(modules.status(false, None), " | a.wgsl | b.wgsl");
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
