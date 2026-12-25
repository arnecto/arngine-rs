//! The cars of a scene and all that is theirs: the system that moves them, the layout they
//! are built from and the assets of their types. They live in a `World` that they are lent,
//! with whatever else stands in it: the obstacles of `Layout` are not theirs to put there.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use rapier3d::prelude::{PhysicsHooks, RigidBodyHandle};

use super::system::CarSystem;
use super::{
    Car, CarBuild, CarEvent, CarId, CarSpawn, CarTimes, CarView, DriveStatus, HitReport, Layout,
    MAX_CARS, SimEvent, TooManyCars,
    launch::{Launch, launch_velocity, spin_rad},
    mass_properties,
    state::StateHashes,
};
use crate::breakage::Breakage;
use crate::car_body::{PART_COUNT, Surface};
use crate::car_model::CarModel;
use crate::car_params::CarParams;
use crate::car_profile::{Phase, Profile};
use crate::car_type::CarType;
use crate::debris::Debris;
use crate::paint_damage::PaintDamage;
use crate::parts::{Part, PartState};
use crate::vehicle::CarInput;
use crate::vehicle::WHEEL_COUNT;
use engine::module::base::{Pose, from_rapier};
use engine::module::hash::Fnv1a64;
use engine::module::world::{ObjectId, System, World};

/// The assets a car of one type is built from.
#[derive(Clone)]
pub(super) struct Kit {
    model: Option<Arc<CarModel>>,
    params: CarParams,
}

/// See the module's description.
pub struct CarSet {
    /// What moves: the cars in the order in which their bodies were added to the world, and
    /// the debris.
    pub(super) moving: CarSystem,
    /// The cars are those of `moving`, in the same order.
    pub(super) layout: Layout,
    /// How often the world and the cars were built anew.
    restarts: u64,
    /// Counts the cars added and removed (not resets), for whoever keeps data per car.
    roster: u64,
    /// Phase times, if `enable_profile` was called; kept through resets.
    profile: Option<Box<Profile>>,
    /// The model and car data last used for each type: what a car of that type is built
    /// from when none of its type is in the scene.
    kits: Vec<Option<Kit>>,
}

/// For the tests of the cars, which look into what moves.
#[cfg(test)]
impl std::ops::Deref for CarSet {
    type Target = CarSystem;

    fn deref(&self) -> &CarSystem {
        &self.moving
    }
}

#[cfg(test)]
impl std::ops::DerefMut for CarSet {
    fn deref_mut(&mut self) -> &mut CarSystem {
        &mut self.moving
    }
}

impl AsMut<CarSet> for CarSet {
    fn as_mut(&mut self) -> &mut CarSet {
        self
    }
}

/// The cars and the world they live in, to change both.
pub struct CarsMut<'a> {
    pub set: &'a mut CarSet,
    pub world: &'a mut World,
}

/// The cars and the world they live in, to read: what draws them and what listens to them
/// get.
#[derive(Clone, Copy)]
pub struct CarsView<'a> {
    set: &'a CarSet,
    world: &'a World,
}

impl<'a> CarsView<'a> {
    /// `set` must be the cars of `world`.
    pub fn new(set: &'a CarSet, world: &'a World) -> Self {
        Self { set, world }
    }

    /// What can be read of each car (for drawing), in the order of the cars; never empty.
    pub fn cars(self) -> impl ExactSizeIterator<Item = CarView<'a>> + 'a {
        self.set.moving.cars.iter().map(move |car| CarView {
            car,
            world: &self.world.physics,
        })
    }

    /// How many cars the scene has: one to `MAX_CARS`.
    pub fn car_count(self) -> usize {
        self.set.moving.cars.len()
    }

    /// The index in `cars` of the car the driver controls.
    pub fn driven_index(self) -> usize {
        self.set.driven_index()
    }

    /// What can be read of the car the driver controls.
    pub fn driven_car(self) -> CarView<'a> {
        CarView {
            car: self.set.driven(),
            world: &self.world.physics,
        }
    }

    /// The name of car `index` for the user: its type and its number among the cars of
    /// that type (`sedan 1`, `crossover 1`, `sedan 2`).
    pub fn car_name(self, index: usize) -> String {
        self.set.car_name(index)
    }

    /// Counts the cars added, removed and reordered (not resets), for whoever keeps data
    /// per car.
    pub fn roster(self) -> u64 {
        self.set.roster()
    }

    /// The type of the driven car as built: that of the model, the car data, the hulls and
    /// the folds in use.
    pub fn car_type(self) -> CarType {
        self.driven_car().car_type()
    }

    /// A type that the layout asks of a car that is not built for it yet (the editor
    /// changed it, or an undo step did). The owner of the car's assets then calls
    /// `switch_type` with those of that type.
    pub fn wanted_type(self) -> Option<CarType> {
        self.set.wanted_type()
    }

    /// The loaded model in use by the driven car; `None` for the generated body.
    pub fn model_handle(self) -> Option<Arc<CarModel>> {
        self.set.driven().model.clone()
    }

    /// The loaded model of each car that has one, with its type.
    pub(crate) fn models(self) -> impl Iterator<Item = (CarType, Arc<CarModel>)> + 'a {
        self.set
            .moving
            .cars
            .iter()
            .filter_map(|car| Some((car.model_type, car.model.clone()?)))
    }

    /// How often the scene has been rebuilt by `reset` (also through R, Enter, loading a
    /// scene or the default scene), so that a listener can tell a restart.
    pub fn restarts(self) -> u64 {
        self.set.restarts()
    }

    /// The car data in use by the driven car.
    pub fn params(self) -> &'a CarParams {
        &self.set.driven().params
    }

    /// The world: physics, props and time.
    pub fn world(self) -> &'a World {
        self.world
    }

    /// Where `reset` puts everything; the obstacles always stand there.
    pub fn layout(self) -> &'a Layout {
        &self.set.layout
    }

    /// World pose of car `id`, if there is one.
    pub fn pose_of_car(self, id: CarId) -> Option<Pose> {
        self.set.pose_of_car(self.world, id)
    }

    /// The index of the car that is the object `id`.
    pub fn index_of_object(self, id: ObjectId) -> Option<usize> {
        self.set.index_of_object(id)
    }

    /// Where the car or obstacle `id` is now.
    pub fn pose_of_object(self, id: ObjectId) -> Option<Pose> {
        self.pose_of_car(CarId(id))
            .or_else(|| self.set.layout.obstacles.pose(id))
    }

    /// The paint damage (looks only).
    pub fn paint(self) -> &'a PaintDamage {
        self.driven_car().paint()
    }

    /// The windows and lamps.
    pub fn breakage(self) -> &'a Breakage {
        self.driven_car().breakage()
    }

    /// The loose shards, chips and sparks.
    pub fn debris(self) -> &'a Debris {
        &self.set.moving.debris
    }

    /// Undamaged positions of the points of `body`.
    pub fn body_rest(self) -> &'a [Vec3] {
        self.driven_car().body_rest()
    }

    /// What happened to all cars in the last step (nothing before the first one), car by
    /// car; each event names its car.
    pub fn step_events(self) -> &'a [SimEvent] {
        self.set.moving.events.all()
    }

    /// The driving state after the last step.
    pub fn drive_status(self) -> DriveStatus {
        self.set.driven().drive_status(&self.world.physics)
    }

    /// The detachable parts, in `PartKind::ALL` order.
    pub fn detachable_parts(self) -> &'a [Part; PART_COUNT] {
        self.driven_car().detachable_parts()
    }

    /// World pose of a part that is loose or off.
    pub fn part_pose(self, part: &Part) -> Option<Pose> {
        self.driven_car().part_pose(part)
    }

    /// Share of the engine force that is left after crash damage.
    pub fn engine_power(self) -> f32 {
        self.set.driven().drive.power
    }

    /// Bent toe of each wheel as it steers, in radians, positive to the left.
    pub fn wheel_toe(self) -> [f32; WHEEL_COUNT] {
        self.set.driven().wheel_toe()
    }

    /// The loaded model, if the car uses one.
    pub fn model(self) -> Option<&'a CarModel> {
        self.driven_car().model()
    }

    /// The body surface in the car frame, as currently dented.
    pub fn body(self) -> &'a Surface {
        self.driven_car().body()
    }

    /// The points of `body` as they are drawn: with the whole-body bending.
    pub fn body_shown(self) -> &'a [Vec3] {
        self.driven_car().body_shown()
    }

    /// The body as dented, without the buckling of the hood (see `body`).
    pub fn body_dented(self) -> &'a [Vec3] {
        self.driven_car().body_dented()
    }

    /// Height of the crease of the buckled hood (m); 0 while it is flat.
    pub fn hood_height(self) -> f32 {
        self.driven_car().hood_height()
    }

    /// Counts the changes of the body shape; 0 means undamaged.
    pub fn damage_version(self) -> u64 {
        self.driven_car().damage_version()
    }

    /// Simulation time in seconds since the start or the last reset.
    pub fn time(self) -> f32 {
        self.world.time()
    }

    pub fn car_pose(self) -> Pose {
        self.driven_car().pose()
    }

    /// Linear and angular velocity of the car.
    pub fn car_velocity(self) -> (Vec3, Vec3) {
        self.set.driven().velocity(&self.world.physics)
    }

    /// World poses of the four wheels (local z is the axle).
    pub fn wheel_poses(self) -> [Pose; WHEEL_COUNT] {
        self.driven_car().wheel_poses()
    }

    /// World poses of what stands still on each wheel: `wheel_poses` without the rolling.
    pub fn hub_poses(self) -> [Pose; WHEEL_COUNT] {
        self.driven_car().hub_poses()
    }

    /// FNV-1a 64-bit hash of the state of the cars, one after the other in their order
    /// (see `Car::hash_state`).
    pub fn state_hash(self) -> u64 {
        self.world.state_hash(&self.set.moving)
    }

    /// The state that `state_hash` covers, per car and component.
    pub fn component_hashes(self) -> StateHashes {
        let physics = &self.world.physics;
        let cars = self.set.moving.cars.iter();
        StateHashes {
            cars: cars.map(|car| car.component_hashes(physics)).collect(),
        }
    }
}

/// What a module of an engine's scene does with its cars: their layout is a part of the
/// scene's, the obstacles are the engine's, and the world is stepped by the scene.
impl CarSet {
    /// No cars yet (`rebuild`).
    pub(crate) fn empty() -> Self {
        let layout = Layout {
            cars: Vec::new(),
            driven: CarId::of(ObjectId::GROUND),
            obstacles: Default::default(),
        };
        Self::new(layout, Vec::new())
    }

    /// Builds the cars of `layout` into a fresh `world`, as a reset does; how long the
    /// cars took.
    pub(crate) fn rebuild(&mut self, world: &mut World, layout: Layout) -> Duration {
        let ids = |layout: &Layout| layout.cars.iter().map(|c| c.id).collect::<Vec<_>>();
        let changed = ids(&layout) != ids(&self.layout);
        self.layout = layout;
        let builds = self.builds_for_layout();
        let start = Instant::now();
        self.fill(world, builds);
        let took = start.elapsed();
        self.restarted(took);
        if changed {
            self.replaced();
        }
        took
    }

    /// Moves car `id` as `place_car` does, but not in the layout.
    pub(crate) fn put_car(&mut self, world: &mut World, id: CarId, pose: Pose) {
        if let Some(index) = self.layout.index_of(id) {
            self.moving.cars[index].place(&mut world.physics, pose);
        }
    }

    /// The part of a step before the physics, with `inputs` for the cars.
    pub(crate) fn before_step(&mut self, world: &mut World, inputs: [Option<CarInput>; MAX_CARS]) {
        self.moving.inputs = inputs;
        self.moving.before_step(world);
    }

    /// See `CarsView::layout`.
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// See `CarsView::step_events`.
    pub(crate) fn step_events(&self) -> &[SimEvent] {
        self.moving.events.all()
    }

    pub(crate) fn contact_hooks(&self) -> &dyn PhysicsHooks {
        self.moving.contact_hooks()
    }

    /// The part of a step after the physics; the step began at `started`.
    pub(crate) fn after_step(&mut self, world: &mut World, started: Instant) {
        self.moving.after_step(world);
        self.record_step(world, started.elapsed());
    }

    /// The car that `body` belongs to: its own body, its wheel shapes or a part that hangs
    /// on it. A part that came off belongs to none.
    pub(crate) fn car_of_body(&self, body: RigidBodyHandle) -> Option<ObjectId> {
        let car = self.moving.cars.iter().find(|car| {
            car.car == body
                || car.wheel_shapes.contains(&body)
                || car
                    .detachable
                    .all()
                    .iter()
                    .any(|part| part.state() == PartState::Loose && part.body() == Some(body))
        })?;
        Some(car.id.object())
    }

    /// The linear and the angular velocity of car `id`.
    pub(crate) fn velocity_of_car(&self, world: &World, id: CarId) -> Option<(Vec3, Vec3)> {
        let car = self.moving.cars.iter().find(|car| car.id == id)?;
        let body = &world.physics.bodies[car.car];
        Some((from_rapier(body.linvel()), from_rapier(body.angvel())))
    }

    pub(crate) fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
        self.moving.hash(world, hasher);
    }
}

impl CarSet {
    /// The set of `layout`, whose cars are still to be built (`fill`). `kits` are the assets
    /// remembered by an earlier build.
    pub(super) fn new(layout: Layout, mut kits: Vec<Option<Kit>>) -> Self {
        kits.resize_with(CarType::count(), || None);
        Self {
            moving: CarSystem::new(Vec::new(), Debris::new(0)),
            layout,
            restarts: 0,
            roster: 0,
            profile: None,
            kits,
        }
    }

    /// Puts one car for each of `builds` into `world` (each of the model, type, car data,
    /// topology of paint and start velocity it holds; a build that may differ in type from
    /// the layout's until the car is rebuilt for it), in place of the cars there were, which
    /// must have been in another world. The cars are added in order, each with its body, its
    /// collision parts and its wheel cylinders.
    pub(super) fn fill(&mut self, world: &mut World, builds: Vec<CarBuild>) {
        self.layout.cars.truncate(builds.len().min(MAX_CARS));
        for car in &self.layout.cars {
            world.ids.use_up(car.id.0);
        }
        let max_pieces = builds.first().map_or_else(
            || CarParams::default().breakage.max_pieces,
            |build| build.params.breakage.max_pieces,
        );
        let mut cars = Vec::with_capacity(MAX_CARS);
        for ((index, build), spawn) in builds.into_iter().enumerate().zip(&self.layout.cars) {
            let pose = spawn.pose;
            self.kits[build.model_type.index()] = Some(Kit {
                model: build.model.clone(),
                params: build.params,
            });
            cars.push(Car::new(&mut world.physics, index, pose, build));
        }
        self.moving = CarSystem::new(cars, Debris::new(max_pieces));
    }

    /// Notes that the world and the cars in it were built anew, and how long it took.
    pub(super) fn restarted(&mut self, took: Duration) {
        self.restarts += 1;
        if let Some(profile) = &mut self.profile {
            profile.record(Phase::SimBuild, took);
        }
    }

    /// Notes that the cars are others than before, for `roster`.
    pub(super) fn replaced(&mut self) {
        self.roster += 1;
    }

    /// Makes every car stand still after the next reset.
    pub(super) fn forget_start_velocities(&mut self) {
        for car in &mut self.moving.cars {
            car.start_velocity = Vec3::ZERO;
        }
    }

    /// The places of the boxes in `World::props` have moved.
    pub fn props_changed(&mut self) {
        self.moving.forget_box_contacts();
    }

    /// The car the driver controls.
    pub(super) fn driven(&self) -> &Car {
        &self.moving.cars[self.driven_index()]
    }

    /// The assets a car of `car_type` is built from: those last used for the type, else
    /// the generated body and the built-in car data.
    fn kit(&self, car_type: CarType) -> Kit {
        self.kits[car_type.index()].clone().unwrap_or(Kit {
            model: None,
            params: CarParams::default(),
        })
    }

    /// Whether there are assets to build a car of `car_type` from.
    pub fn has_kit(&self, car_type: CarType) -> bool {
        self.kits[car_type.index()].is_some()
    }

    /// Sets the model (`None`: the generated body) and car data that cars of `car_type`
    /// are built from from now on. The cars in the scene stay as they are.
    pub fn set_kit(&mut self, car_type: CarType, model: Option<Arc<CarModel>>, params: CarParams) {
        self.kits[car_type.index()] = Some(Kit { model, params });
    }

    /// The index in `cars` of the car the driver controls.
    pub fn driven_index(&self) -> usize {
        self.layout.driven_index()
    }

    /// Makes car `index` the one the driver controls; false (nothing changes) if there is
    /// no such car. The layout keeps it, so a saved scene does too.
    pub fn set_driven(&mut self, index: usize) -> bool {
        let found = self.layout.cars.get(index).map(|spawn| spawn.id);
        if let Some(id) = found {
            self.layout.driven = id;
        }
        found.is_some()
    }

    /// Hands the driving to the next car, after the last to the first (Tab).
    pub fn cycle_driven(&mut self) {
        self.set_driven((self.driven_index() + 1) % self.moving.cars.len());
    }

    /// The name of car `index` for the user: its type and its number among the cars of
    /// that type (`sedan 1`, `crossover 1`, `sedan 2`).
    pub fn car_name(&self, index: usize) -> String {
        self.layout.cars.get(index).map_or_else(
            || "nothing".to_string(),
            |spawn| format!("{} {}", spawn.car_type.name(), spawn.number),
        )
    }

    /// Counts the cars added, removed and reordered (not resets), for whoever keeps data
    /// per car.
    pub fn roster(&self) -> u64 {
        self.roster
    }

    /// Adds a car of `car_type` at `pose`, at rest and with no launch, to the end of the
    /// cars, from the model and car data last used for the type (the generated body and
    /// the built-in data if there were none). Returns its index. The layout gets it too,
    /// so that a reset brings it back.
    pub fn add_car(
        &mut self,
        world: &mut World,
        car_type: CarType,
        pose: Pose,
    ) -> Result<usize, TooManyCars> {
        let kit = self.kit(car_type);
        self.add_car_built(world, car_type, pose, kit.model, kit.params)
    }

    /// `add_car` with the model (`None`: the generated body) and car data to build it from.
    pub fn add_car_built(
        &mut self,
        world: &mut World,
        car_type: CarType,
        pose: Pose,
        model: Option<Arc<CarModel>>,
        params: CarParams,
    ) -> Result<usize, TooManyCars> {
        if self.moving.cars.len() >= MAX_CARS {
            return Err(TooManyCars);
        }
        let spawn = CarSpawn {
            id: CarId(world.ids.issue()),
            car_type,
            number: self.layout.next_number(car_type, None),
            pose,
            launch: Launch::default(),
        };
        self.set_kit(car_type, model, params);
        let index = self.moving.cars.len();
        self.insert_car(world, index, spawn);
        self.cars_changed();
        Ok(index)
    }

    /// Takes car `index` out of the scene and the layout; false (nothing changes) if there
    /// is no such car or it is the only one. The cars after it move up one place. If it
    /// was the driven one, the car now at its place (or the last) is driven.
    pub fn remove_car(&mut self, world: &mut World, index: usize) -> bool {
        if self.moving.cars.len() <= 1 || index >= self.moving.cars.len() {
            return false;
        }
        let driven = self.layout.cars[index].id == self.layout.driven;
        self.take_out(world, index);
        if driven {
            self.set_driven(index.min(self.moving.cars.len() - 1));
        }
        self.cars_changed();
        true
    }

    /// Puts a new car into the world and at `index` of the cars and the layout, from the
    /// assets of its type. `cars_changed` must follow.
    fn insert_car(&mut self, world: &mut World, index: usize, spawn: CarSpawn) {
        let kit = self.kit(spawn.car_type);
        // The same body of the same type has the same topology of paint.
        let paint = self
            .moving
            .cars
            .iter()
            .find(|car| {
                car.model_type == spawn.car_type
                    && match (&car.model, &kit.model) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            })
            .map(|car| car.paint.topology());
        let build = CarBuild {
            id: spawn.id,
            model: kit.model,
            model_type: spawn.car_type,
            params: kit.params,
            paint,
            start_velocity: Vec3::ZERO,
        };
        let car = Car::new(&mut world.physics, index, spawn.pose, build);
        self.moving.cars.insert(index, car);
        self.layout.cars.insert(index, spawn);
        world.ids.use_up(spawn.id.0);
    }

    /// Takes car `index` out of the world, the cars and the layout. `cars_changed` must
    /// follow.
    fn take_out(&mut self, world: &mut World, index: usize) {
        let gone = self.moving.cars.remove(index);
        gone.remove_from(&mut world.physics);
        self.layout.cars.remove(index);
    }

    /// Brings what depends on the list of cars up to date.
    fn cars_changed(&mut self) {
        self.moving.cars_changed();
        self.roster += 1;
    }

    /// What each car of the layout is built from when the scene is rebuilt: a car that is
    /// there and of the layout's type gives its own model, car data, topology of paint and
    /// start velocity; any other is built from the assets last used for its type. A car
    /// whose type has no such assets yet stays as built (`wanted_type` tells).
    pub(super) fn builds_for_layout(&mut self) -> Vec<CarBuild> {
        let mut builds = Vec::with_capacity(MAX_CARS);
        for index in 0..self.layout.cars.len().min(MAX_CARS) {
            let CarSpawn { id, car_type, .. } = self.layout.cars[index];
            let known = self.kits[car_type.index()].is_some();
            let kit = self.kit(car_type);
            let from_kit = |start_velocity| CarBuild {
                id,
                model: kit.model,
                model_type: car_type,
                params: kit.params,
                paint: None,
                start_velocity,
            };
            builds.push(match self.moving.cars.iter_mut().find(|car| car.id == id) {
                Some(car) if car.model_type == car_type || !known => CarBuild {
                    id,
                    model: car.model.take(),
                    model_type: car.model_type,
                    params: car.params,
                    paint: Some(car.paint.topology()),
                    start_velocity: car.start_velocity,
                },
                Some(car) => from_kit(car.start_velocity),
                None => from_kit(Vec3::ZERO),
            });
        }
        builds
    }

    /// A type that the layout asks of a car that is not built for it yet (the editor
    /// changed it, or an undo step did). The owner of the car's assets then calls
    /// `switch_type` with those of that type.
    pub fn wanted_type(&self) -> Option<CarType> {
        self.layout
            .cars
            .iter()
            .zip(&self.moving.cars)
            .find(|(spawn, car)| spawn.car_type != car.model_type)
            .map(|(spawn, _)| spawn.car_type)
    }

    /// Asks for car `id` to be of `car_type`: only the layout changes (see
    /// `wanted_type`), and the car gets the next number of that type.
    pub fn set_car_type(&mut self, id: CarId, car_type: CarType) {
        let number = self.layout.next_number(car_type, Some(id));
        if let Some(spawn) = self.layout.cars.iter_mut().find(|c| c.id == id)
            && spawn.car_type != car_type
        {
            spawn.car_type = car_type;
            spawn.number = number;
        }
    }

    /// Sets how Enter launches car `id`, within the editor's limits.
    pub fn set_launch(&mut self, id: CarId, launch: Launch) {
        if let Some(spawn) = self.layout.cars.iter_mut().find(|c| c.id == id) {
            spawn.launch = launch.limited();
        }
    }

    /// Builds anew each car that the layout wants of the `wanted_type`, with that type's
    /// `model` (`None`: the generated body) and car data. Such a car is undamaged and at
    /// rest at its place in the layout; every other car keeps its damage and motion.
    pub fn switch_type(
        &mut self,
        world: &mut World,
        model: Option<Arc<CarModel>>,
        params: CarParams,
    ) {
        let Some(car_type) = self.wanted_type() else {
            return;
        };
        self.set_kit(car_type, model, params);
        for index in 0..self.moving.cars.len() {
            let spawn = self.layout.cars[index];
            if spawn.car_type == car_type && self.moving.cars[index].model_type != car_type {
                self.take_out(world, index);
                self.insert_car(world, index, spawn);
            }
        }
        self.cars_changed();
    }

    /// How often the scene has been rebuilt by `reset` (also through R, Enter, loading a
    /// scene or the default scene), so that a listener can tell a restart.
    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    /// Changes the car data of the driven car while it runs, without repairing it.
    /// `params` must be values that `CarParams::from_json` accepts.
    ///
    /// At once: mass, engine, brakes, steering, suspension, tyres, hinge stretch and the
    /// bend of already damaged wheels. From the next crushing: damage zones, the loosen
    /// and break-off depths and the engine damage (power already lost stays lost). Parts
    /// that are already loose or off keep their mass until `reset`.
    pub fn set_params(&mut self, world: &mut World, params: CarParams) {
        self.apply_params(world, self.driven_index(), params);
    }

    /// `set_params` for every car of `car_type`: the file of a type changed.
    pub fn set_type_params(&mut self, world: &mut World, car_type: CarType, params: CarParams) {
        // Also for the cars of the type that are added later.
        if let Some(kit) = &mut self.kits[car_type.index()] {
            kit.params = params;
        }
        for index in 0..self.moving.cars.len() {
            if self.moving.cars[index].model_type == car_type {
                self.apply_params(world, index, params);
            }
        }
    }

    fn apply_params(&mut self, world: &mut World, index: usize, params: CarParams) {
        let car = &mut self.moving.cars[index];
        if let Some(kit) = &mut self.kits[car.model_type.index()] {
            kit.params = params;
        }
        if params == car.params {
            return;
        }
        if params.mass != car.params.mass {
            world.physics.bodies[car.car]
                .set_additional_mass_properties(mass_properties(&params.mass), true);
        }
        car.params = params;
        self.moving.debris.set_capacity(params.breakage.max_pieces);
        car.vehicle.set_params(&params);
        car.apply_drive_damage();
        car.reported.0 = car.wheel_toe();
    }

    /// Moves car `id` to `pose` at rest, keeping its damage; hanging parts go with it.
    /// `reset` then puts it there too. Does nothing if there is no such car.
    pub fn place_car(&mut self, world: &mut World, id: CarId, pose: Pose) {
        if let Some(index) = self.layout.index_of(id) {
            self.moving.cars[index].place(&mut world.physics, pose);
            self.layout.cars[index].pose = pose;
        }
    }

    /// World pose of car `id`, if there is one.
    pub fn pose_of_car(&self, world: &World, id: CarId) -> Option<Pose> {
        let car = self.moving.cars.iter().find(|car| car.id == id)?;
        Some(car.pose(&world.physics))
    }

    /// The index of the car that is the object `id`.
    pub fn index_of_object(&self, id: ObjectId) -> Option<usize> {
        let mut cars = self.moving.cars.iter();
        cars.position(|car| car.id.0 == id)
    }

    /// Changes the cars to those of `layout` without touching the damage of the cars that
    /// stay; `layout.obstacles` is left alone. A car is moved only if the layout has it
    /// somewhere else than the current one; a car the layout lacks is taken out, and one it
    /// has in addition is built undamaged. A change of type is left to `wanted_type`.
    pub fn set_cars(&mut self, world: &mut World, layout: &Layout) {
        let wanted = &layout.cars[..layout.cars.len().min(MAX_CARS)];
        let mut changed = false;
        // Put in the new ones before taking out, so that there is always a car.
        for (index, &target) in wanted.iter().enumerate() {
            match self.layout.index_of(target.id) {
                Some(found) => {
                    if found != index {
                        let car = self.moving.cars.remove(found);
                        let spawn = self.layout.cars.remove(found);
                        self.moving.cars.insert(index, car);
                        self.layout.cars.insert(index, spawn);
                        changed = true;
                    }
                    if self.layout.cars[index].pose != target.pose {
                        self.moving.cars[index].place(&mut world.physics, target.pose);
                    }
                    self.layout.cars[index] = target;
                }
                None => {
                    self.insert_car(world, index, target);
                    changed = true;
                }
            }
        }
        while self.moving.cars.len() > wanted.len().max(1) {
            self.take_out(world, self.moving.cars.len() - 1);
            changed = true;
        }
        self.layout.driven = layout.driven;
        if changed {
            self.cars_changed();
        }
    }

    /// Gives every car the velocity and spin of its launch in the layout, relative to its
    /// heading; a car without a launch is left as it is.
    pub fn launch_all(&mut self, world: &mut World) {
        for (car, spawn) in self.moving.cars.iter_mut().zip(&self.layout.cars) {
            let launch = spawn.launch;
            if launch.is_still() {
                continue;
            }
            let rotation = car.pose(&world.physics).rotation;
            let velocity = launch_velocity(launch.speed_kmh, launch.direction, rotation);
            car.launch_spinning(&mut world.physics, velocity, spin_rad(launch.spin_dps));
        }
    }

    /// Gives the driven car the velocity `velocity` without any spin.
    pub fn launch(&mut self, world: &mut World, velocity: Vec3) {
        self.launch_spinning(world, velocity, Vec3::ZERO);
    }

    /// Gives the driven car the velocity `velocity` and the spin `spin` (rad/s about the
    /// car's own x, y and z axes: roll to the right, yaw to the left, pitch nose up).
    pub fn launch_spinning(&mut self, world: &mut World, velocity: Vec3, spin: Vec3) {
        let driven = self.driven_index();
        self.moving.cars[driven].launch_spinning(&mut world.physics, velocity, spin);
    }

    /// Runs one step of the world with the cars in it, with a driver in any of the cars, by
    /// index; one without gets no input.
    pub fn step(&mut self, world: &mut World, inputs: [Option<CarInput>; MAX_CARS]) {
        let start = Instant::now();
        self.moving.inputs = inputs;
        world.step(&mut self.moving);
        self.record_step(world, start.elapsed());
    }

    /// Adds the times of the step just run to the profile, if there is one, and clears
    /// those the cars gathered.
    fn record_step(&mut self, world: &World, total: Duration) {
        let mut sum = CarTimes::default();
        let mut dented = false;
        for car in &mut self.moving.cars {
            let times = std::mem::take(&mut car.times);
            sum.crumple += times.crumple;
            sum.bend += times.bend;
            sum.hulls += times.hulls;
            dented |= car.damage_version != car.carry.damage_version;
        }
        let Some(profile) = &mut self.profile else {
            return;
        };
        profile.record(Phase::Step, total);
        profile.record(Phase::Rapier, world.physics_time());
        if dented {
            profile.record(Phase::Crushing, self.moving.crush_time);
        }
        profile.record_nonzero(Phase::Crumple, sum.crumple);
        profile.record_nonzero(Phase::LatticeBend, sum.bend);
        profile.record_nonzero(Phase::Hulls, sum.hulls);
    }

    /// Starts gathering phase times of the steps and resets (`--profile`).
    pub fn enable_profile(&mut self) {
        self.profile.get_or_insert_default();
    }

    /// The times gathered since `enable_profile`; gathering stops.
    pub fn take_profile(&mut self) -> Option<Box<Profile>> {
        self.profile.take()
    }

    /// The summary of a hit that has ended since the last call, of any car (the first
    /// car's first).
    pub fn take_hit_report(&mut self) -> Option<HitReport> {
        self.moving
            .cars
            .iter_mut()
            .find_map(|car| car.report.take())
    }

    /// The oldest event that has not been taken yet, of any car (the first car's first).
    pub fn take_event(&mut self) -> Option<CarEvent> {
        self.moving
            .cars
            .iter_mut()
            .find_map(|car| car.events.pop_front())
    }
}
