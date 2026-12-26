//! The cars as a module of the engine's scene (`engine::module::scene`,
//! `docs/PLAN_SCENE.md`): their bodies and steps, the data files and models of their types,
//! their keys and their part of the window. The layout, the obstacles, the camera, the
//! editor and the level files are the scene's.
//!
//! Also here: what the scene and the program on `CarSim` both do with cars.

use std::any::Any;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use glam::Vec3;
use rapier3d::prelude::{ColliderHandle, PhysicsHooks};

use crate::breakage::{PaneKind, PaneState};
use crate::car::{
    self, CarEvent, CarId, CarSpawn, CarsMut, CarsView, HitReport, Layout, MAX_CARS, SimEvent,
};
use crate::car_model::CarLibrary;
use crate::car_objects::{self, DIRECTION, DRIVEN, SPEED};
use crate::car_params::CarFiles;
use crate::car_profile::{Phase, Profile, RenderStats};
use crate::car_renderer::{self, CarLayer};
use crate::car_type::CarType;
use crate::game;
use crate::hooks::{CarHooks, FrameInfo, NoHooks};
use crate::parts::PartState;
use crate::vehicle::CarInput;
use engine::ModuleEvent;
use engine::module::app::RunReport;
use engine::module::base::Pose;
use engine::module::hash::Fnv1a64;
use engine::module::hot_reload::WatchList;
use engine::module::input::{Binding, Input, KeyCode};
use engine::module::level::files::DataReport;
use engine::module::level::{Level, LevelObject};
use engine::module::log;
use engine::module::object::{Catalog, Value};
use engine::module::render::{FrameCost, RenderLayer, SceneRenderer};
use engine::module::scene::{
    FrameEnd, KeyAction, KeyContext, LayerFrame, SceneModule, SceneObject,
};
use engine::module::world::{ObjectId, System, World};

// The held actions of the cars. The arrows drive but do not fly: in edit mode they are
// editor commands.
pub(crate) const THROTTLE: &str = "throttle";
pub(crate) const REVERSE: &str = "reverse";
const LEFT: &str = "left";
const RIGHT: &str = "right";
const HANDBRAKE: &str = "handbrake";

pub(crate) const BINDINGS: [Binding; 5] = [
    Binding::new(THROTTLE, &[KeyCode::KeyW, KeyCode::ArrowUp]),
    Binding::new(REVERSE, &[KeyCode::KeyS, KeyCode::ArrowDown]),
    Binding::new(LEFT, &[KeyCode::KeyA, KeyCode::ArrowLeft]),
    Binding::new(RIGHT, &[KeyCode::KeyD, KeyCode::ArrowRight]),
    Binding::new(HANDBRAKE, &[KeyCode::Space]),
];

/// How much one press of + or - changes the launch speed.
#[cfg(feature = "editor")]
const SPEED_STEP_KMH: i32 = 10;

pub fn car_input(input: &Input) -> CarInput {
    CarInput {
        throttle: input.down(THROTTLE),
        reverse: input.down(REVERSE),
        left: input.down(LEFT),
        right: input.down(RIGHT),
        handbrake: input.down(HANDBRAKE),
    }
}

/// What the car scene measured, for `--frames` and `--profile`.
#[derive(Debug, Default)]
pub struct CarMeasurements {
    /// Of the car renderer, if it was asked to measure.
    pub render: Option<Box<RenderStats>>,
    /// Of the car simulation, if it was asked to measure.
    pub sim: Option<Box<Profile>>,
    /// Names of the cars at the end, by index.
    pub car_names: Vec<String>,
}

impl CarMeasurements {
    /// The car measurements in `report`, if the car scene made it.
    pub fn take(report: &mut RunReport) -> Option<Self> {
        let measured = report.measurements.take()?;
        measured.downcast().ok().map(|boxed| *boxed)
    }
}

/// The car module. It has no cars until its scene builds it.
pub struct CarModule {
    set: car::CarSet,
    /// The type of the driven car of the scene the program begins with.
    car_type: CarType,
    /// The car data files of all types, hot reloaded.
    files: CarFiles,
    /// The models of the car types.
    library: CarLibrary,
    /// Made with the renderer.
    layer: Option<CarLayer>,
    /// Code outside the engine that follows the cars (`hooks`). Never locked: the lock
    /// is there because the engine wants a module to be `Sync`.
    hooks: Mutex<Box<dyn CarHooks + Send>>,
    /// What is held in each car in the coming step.
    commands: [Option<CarInput>; MAX_CARS],
    /// When the step that runs began.
    stepping: Instant,
    /// Whether the cars have been built once.
    built: bool,
    /// Whether the steps are being timed (`enable_profile`).
    profiling: bool,
    /// Times of loading and building until then.
    load: Profile,
}

impl CarModule {
    /// The cars with the data from `assets`, ready for a scene that begins with a car of
    /// `car_type`, whose model is read now. A file that cannot be used is logged (the
    /// model) or said by `report` (the car data), and the built-in data are used.
    pub fn open(assets: Option<PathBuf>, car_type: CarType) -> Self {
        let files = CarFiles::read_all(assets.clone());
        let mut set = car::CarSet::empty();
        let mut library = CarLibrary::empty(assets);
        let mut load = Profile::default();
        let start = Instant::now();
        library.provide(&mut set, [car_type], &files);
        load.record(Phase::ModelLoad, start.elapsed());
        Self {
            set,
            car_type,
            files,
            library,
            layer: None,
            hooks: Mutex::new(Box::new(NoHooks)),
            commands: [None; MAX_CARS],
            stepping: Instant::now(),
            built: false,
            profiling: false,
            load,
        }
    }

    /// Lets `hooks` follow the cars.
    pub fn set_hooks(&mut self, hooks: Box<dyn CarHooks + Send>) {
        self.hooks = Mutex::new(hooks);
    }

    /// Starts gathering phase times of the steps and rebuilds (`--profile`); what loading
    /// and building took until now is in `take_measurements`, too.
    pub fn enable_profile(&mut self) {
        self.profiling = true;
        self.set.enable_profile();
    }

    /// The lines of the data files that could not be used.
    pub fn file_errors(&self) -> impl Iterator<Item = &str> {
        let errors = self.files.statuses().iter().filter(|status| status.error);
        errors.map(|status| status.text.as_str())
    }

    /// The cars, to read, with the world they are in.
    pub fn view<'a>(&'a self, world: &'a World) -> CarsView<'a> {
        CarsView::new(&self.set, world)
    }

    /// The cars, to change.
    pub fn cars_mut(&mut self) -> &mut car::CarSet {
        &mut self.set
    }

    /// Where everything of the cars stands after a reset; without the obstacles.
    pub fn layout<'a>(&'a self, world: &'a World) -> &'a Layout {
        self.view(world).layout()
    }

    /// Holds `inputs`, by the index of the car, in the coming step; a car without one coasts.
    pub(crate) fn drive_all(&mut self, inputs: [Option<CarInput>; MAX_CARS]) {
        self.commands = inputs;
    }

    /// Holds `input` in the driven car in the coming step.
    pub fn drive_driven(&mut self, input: CarInput) {
        if let Some(command) = self.commands.get_mut(self.set.driven_index()) {
            *command = Some(input);
        }
    }

    /// Holds `input` in a car in the coming step; returns whether there is one with this
    /// id.
    pub(crate) fn drive_car(&mut self, id: ObjectId, input: CarInput) -> bool {
        let index = self.set.index_of_object(id);
        let command = index.and_then(|index| self.commands.get_mut(index));
        command.is_some_and(|command| {
            *command = Some(input);
            true
        })
    }

    /// The cars of `objects`, in their order; the one that is driven has the flag, else the
    /// first.
    fn layout_of(objects: &[SceneObject]) -> Layout {
        let cars: Vec<CarSpawn> = objects
            .iter()
            .take(MAX_CARS)
            .map(|object| CarSpawn {
                id: CarId::of(object.id),
                car_type: car_objects::car_type(&object.object.values),
                number: object.object.number,
                pose: object.object.pose,
                launch: car_objects::launch(&object.object.values).limited(),
            })
            .collect();
        let driven = objects
            .iter()
            .find(|object| object.object.values.flag(DRIVEN))
            .or_else(|| objects.first());
        Layout {
            driven: CarId::of(driven.map_or(ObjectId::GROUND, |object| object.id)),
            cars,
            obstacles: Default::default(),
        }
    }

    /// Reads what the cars of `layout` need; how long it took.
    fn provide(&mut self, layout: &Layout) -> Duration {
        let start = Instant::now();
        let types = layout.cars.iter().map(|car| car.car_type);
        self.library.provide(&mut self.set, types, &self.files);
        start.elapsed()
    }

    /// The default scene with a car of `car_type`: what `CarSim` begins with.
    fn default_level(car_type: CarType) -> Level {
        let layout = Layout::default();
        let cars = layout.cars.iter().map(|car| LevelObject {
            kind: car_objects::car_kind(),
            number: car.number,
            pose: car.pose,
            values: car_objects::car_values(car_type, true, car.launch),
        });
        let obstacles = layout.obstacles.iter().map(|obstacle| LevelObject {
            kind: car_objects::kind_of(obstacle.kind),
            number: obstacle.number,
            pose: obstacle.pose,
            values: Default::default(),
        });
        Level {
            objects: cars.chain(obstacles).collect(),
            ..Level::default()
        }
    }

    /// Tells the hooks and the user what a step did.
    fn report_step(&mut self, world: &World) {
        let hooks = self.hooks.get_mut().unwrap_or_else(PoisonError::into_inner);
        hooks.after_step(CarsView::new(&self.set, world));
        while let Some(hit) = self.set.take_hit_report() {
            log_hit(CarsView::new(&self.set, world), &hit);
        }
        while let Some(event) = self.set.take_event() {
            log_car_event(event);
        }
    }

    fn hooks(&mut self) -> &mut (dyn CarHooks + Send) {
        let hooks = self.hooks.get_mut().unwrap_or_else(PoisonError::into_inner);
        &mut **hooks
    }
}

impl System for CarModule {
    fn before_step(&mut self, world: &mut World) {
        self.stepping = Instant::now();
        let commands = std::mem::take(&mut self.commands);
        self.set.before_step(world, commands);
    }

    fn contact_hooks(&self) -> &dyn PhysicsHooks {
        self.set.contact_hooks()
    }

    fn after_step(&mut self, world: &mut World) {
        self.set.after_step(world, self.stepping);
        self.report_step(world);
    }

    fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
        self.set.hash(world, hasher);
    }
}

impl SceneModule for CarModule {
    fn catalog(&self) -> &'static Catalog {
        car_objects::module_catalog()
    }

    fn start(&self) -> Option<Level> {
        Some(Self::default_level(CarType::default()))
    }

    fn first(&self) -> Option<Level> {
        (self.car_type != CarType::default()).then(|| Self::default_level(self.car_type))
    }

    fn build(&mut self, world: &mut World, objects: &[SceneObject]) {
        let layout = Self::layout_of(objects);
        let model_time = self.provide(&layout);
        let build_time = self.set.rebuild(world, layout);
        if !self.profiling {
            // The first model was read by `open`.
            if self.built {
                self.load.record(Phase::ModelLoad, model_time);
            }
            self.load.record(Phase::SimBuild, build_time);
        }
        self.built = true;
        self.commands = [None; MAX_CARS];
    }

    fn change(&mut self, world: &mut World, objects: &[SceneObject]) {
        let layout = Self::layout_of(objects);
        self.provide(&layout);
        self.set.set_cars(world, &layout);
    }

    fn put(&mut self, world: &mut World, id: ObjectId, pose: Pose) {
        self.set.put_car(world, CarId::of(id), pose);
    }

    fn begin(&mut self, world: &mut World) {
        self.set.launch_all(world);
    }

    fn props_changed(&mut self) {
        self.set.props_changed();
    }

    fn pose(&self, world: &World, id: ObjectId) -> Option<Pose> {
        self.set.pose_of_car(world, CarId::of(id))
    }

    /// The cars. Parts that came off are not objects of the level.
    fn movers(&self, world: &World, each: &mut dyn FnMut(ObjectId, Vec3)) {
        let view = self.view(world);
        for (spawn, car) in view.layout().cars.iter().zip(view.cars()) {
            each(spawn.id.object(), car.pose().position);
        }
    }

    fn object_of(&self, world: &World, collider: ColliderHandle) -> Option<ObjectId> {
        let body = world.physics.colliders.get(collider)?.parent()?;
        self.set.car_of_body(body)
    }

    fn velocity(&self, world: &World, id: ObjectId) -> Option<(Vec3, Vec3)> {
        self.set.velocity_of_car(world, CarId::of(id))
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        for event in self.set.step_events() {
            if let Some(event) = module_event(self.set.layout(), event) {
                each(event);
            }
        }
    }

    /// The driven car.
    fn subject(&self) -> Option<ObjectId> {
        let layout = self.set.layout();
        let car = layout.cars.get(layout.driven_index());
        car.map(|car| car.id.object())
    }

    fn create_layer(
        &mut self,
        world: &World,
        renderer: &SceneRenderer,
        _measure: bool,
    ) -> Result<(), String> {
        let view = CarsView::new(&self.set, world);
        self.layer = Some(CarLayer::new(renderer.gpu(), view)?);
        Ok(())
    }

    fn load_shader(&mut self, renderer: &SceneRenderer) -> Result<(), String> {
        match &mut self.layer {
            Some(layer) => layer.load_shader(renderer),
            None => Ok(()),
        }
    }

    fn ready(&self) -> bool {
        self.layer.as_ref().is_some_and(CarLayer::ready)
    }

    fn use_shader(&mut self) {
        if let Some(layer) = &mut self.layer {
            layer.use_shader();
        }
    }

    fn before_frame(&mut self, world: &mut World, editing: bool) {
        // So that the editor can add, load and bring back cars. Each model is read once.
        if editing {
            self.library
                .provide(&mut self.set, CarType::all(), &self.files);
        }
        let cars = CarsMut {
            set: &mut self.set,
            world,
        };
        if let Some(car_type) = self.library.sync(cars, &self.files) {
            log::info("car", format_args!("car rebuilt as {}", car_type.name()));
        }
    }

    fn prepare(&mut self, world: &World, frame: &LayerFrame) -> bool {
        let view = CarsView::new(&self.set, world);
        self.layer.as_mut().is_none_or(|layer| {
            layer.prepare(
                frame.gpu,
                view,
                frame.followed,
                frame.focus,
                frame.highlight,
            )
        })
    }

    fn layer(&self) -> Option<&dyn RenderLayer> {
        self.layer.as_ref().map(|layer| layer as &dyn RenderLayer)
    }

    fn renderer_created(&mut self, took: Duration) {
        if let Some(layer) = &mut self.layer {
            layer.enable_stats(took);
        }
    }

    fn drawn(&mut self, cost: &FrameCost) {
        if let Some(layer) = &mut self.layer {
            layer.drawn(cost);
        }
    }

    fn after_frame(&mut self, world: &World, frame: &FrameEnd) {
        let info = FrameInfo {
            seconds: frame.seconds,
            editing: frame.editing,
            eye: frame.eye,
            target: frame.target,
        };
        let hooks = self.hooks.get_mut().unwrap_or_else(PoisonError::into_inner);
        hooks.frame(CarsView::new(&self.set, world), &info);
    }

    /// The car shader and the data files of all car types, whatever is driven, in the
    /// order of the car list.
    fn watch_list(&self) -> WatchList {
        WatchList {
            shaders: vec![car_renderer::SHADER_FILE],
            files: CarType::all()
                .map(|car_type| PathBuf::from(car_type.data_file()))
                .collect(),
        }
    }

    /// The car models are read once, so the shaders are all the cars reload beside the
    /// car data.
    fn file_changed(&mut self, world: &mut World, index: usize, first_change: Instant) {
        if let Some(car_type) = CarType::all().nth(index) {
            let cars = CarsMut {
                set: &mut self.set,
                world,
            };
            self.files.reload(car_type, cars);
            log_car_reload(&self.files, car_type, first_change);
        }
    }

    fn report(&self) -> DataReport<'_> {
        DataReport {
            title: "Car data",
            lines: self.files.statuses(),
        }
    }

    fn bindings(&self) -> &'static [Binding] {
        &BINDINGS
    }

    fn drive(&mut self, input: &Input) {
        self.drive_driven(car_input(input));
    }

    fn scripted(&mut self, tick: u64) {
        self.drive_driven(car::scripted_input(tick));
    }

    fn key_pressed(&mut self, key: KeyCode) {
        self.hooks().key_pressed(key);
    }

    /// Tab hands the driving on while the scene runs. With the editor, + and - change the
    /// launch speed and T the launch direction of the selected car, else the driven one,
    /// each press as a step that can be undone.
    fn key(&mut self, key: KeyCode, context: &KeyContext) -> Option<KeyAction> {
        let layout = self.set.layout();
        if key == KeyCode::Tab {
            // Edit mode leaves Tab to the panels (focus).
            if context.repeat || context.editing {
                return None;
            }
            let count = layout.cars.len();
            let next = (layout.driven_index() + 1) % count.max(1);
            let id = layout.cars.get(next)?.id.object();
            if count > 1 {
                log::info("car", format_args!("driving {}", self.set.car_name(next)));
            }
            return Some(KeyAction::Set {
                id,
                property: DRIVEN,
                value: Value::Flag(true),
                undo_step: false,
            });
        }
        launch_key(layout, key, context.selected)
    }

    fn status(&self, editing: bool, selected: Option<ObjectId>) -> String {
        car_objects::status(self.set.layout(), editing, selected)
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        let mut sim = self.set.take_profile();
        if let Some(sim) = &mut sim {
            sim.add(&self.load);
        }
        let count = self.set.layout().cars.len();
        Some(Box::new(CarMeasurements {
            render: self.layer.as_mut().and_then(|layer| layer.take_stats()),
            sim,
            car_names: (0..count).map(|i| self.set.car_name(i)).collect(),
        }))
    }
}

/// What a launch key changes, as an action for the scene.
#[cfg(feature = "editor")]
fn launch_key(layout: &Layout, key: KeyCode, selected: Option<ObjectId>) -> Option<KeyAction> {
    let (property, step) = match key {
        KeyCode::Equal | KeyCode::NumpadAdd => (SPEED, SPEED_STEP_KMH),
        KeyCode::Minus | KeyCode::NumpadSubtract => (SPEED, -SPEED_STEP_KMH),
        KeyCode::KeyT => (DIRECTION, 1),
        _ => return None,
    };
    let car = layout.car(car_objects::target(layout, selected))?;
    let value = car_objects::car_value(property, car.car_type, false, car.launch);
    // The property keeps the speed within its limits, and the directions go round.
    let value = match (value, car_objects::car_kind().property(property)) {
        (Value::Integer(speed), _) => Value::Integer(speed + step),
        (Value::Choice(index), Some(known)) => known.next_option(index),
        _ => return None,
    };
    Some(KeyAction::Set {
        id: car.id.object(),
        property,
        value,
        undo_step: true,
    })
}

/// Without the editor the launch keys have no meaning.
#[cfg(not(feature = "editor"))]
fn launch_key(_layout: &Layout, _key: KeyCode, _selected: Option<ObjectId>) -> Option<KeyAction> {
    let _ = (SPEED, DIRECTION);
    None
}

pub(crate) fn log_hit(cars: CarsView, hit: &HitReport) {
    let who = match hit.other_car {
        Some(other) => {
            format!(
                "{} against {}, ",
                cars.car_name(hit.car),
                cars.car_name(other)
            )
        }
        None => String::new(),
    };
    log::info(
        "car",
        format_args!(
            "{who}hit at {:.1} m/s, {} zone, crushed {:.2} m over {} steps",
            hit.speed, hit.zone, hit.depth, hit.steps
        ),
    );
}

pub(crate) fn log_car_event(event: CarEvent) {
    match event {
        CarEvent::Part(kind, PartState::Loose) => {
            log::info("car", format_args!("{} loose", kind.name()))
        }
        CarEvent::Part(kind, _) => log::info("car", format_args!("{} off", kind.name())),
        CarEvent::WheelBent { wheel, toe } => {
            let name = ["front left", "front right", "rear left", "rear right"][wheel];
            log::info(
                "car",
                format_args!("{name} wheel bent, toe {:.1} degrees", toe.to_degrees()),
            );
        }
        CarEvent::EnginePower(share) => {
            log::info(
                "car",
                format_args!("engine damaged, power {:.0} %", share * 100.0),
            );
        }
    }
}

pub(crate) fn log_car_reload(car_files: &CarFiles, car_type: CarType, first_change: Instant) {
    let status = car_files.status(car_type);
    if status.error {
        log::error("car", format_args!("{}", status.text));
    } else {
        log::info(
            "car",
            format_args!(
                "car parameters {} reloaded ({} ms after change detected)",
                car_type.data_file(),
                first_change.elapsed().as_millis()
            ),
        );
    }
}

/// An event of the simulation as a game gets it (`game` has the names); `None` for one that
/// says that nothing is broken.
pub(crate) fn module_event(layout: &Layout, event: &SimEvent) -> Option<ModuleEvent> {
    let object = |car: usize| layout.cars.get(car).map(|car| car.id.object());
    let mut told = ModuleEvent {
        name: "",
        object: object(event.car())?,
        other: None,
        part: "",
        position: Vec3::ZERO,
        amount: 0.0,
    };
    (told.name, told.part, told.position) = match *event {
        SimEvent::Impact {
            other_car,
            position,
            speed,
            ground,
            ..
        } => {
            let ground = ground.then_some(ObjectId::GROUND);
            told.other = other_car.and_then(object).or(ground);
            told.amount = speed;
            (game::IMPACT, "", position)
        }
        SimEvent::Pane {
            kind,
            state,
            position,
            ..
        } => {
            let name = match state {
                PaneState::Intact => return None,
                PaneState::Cracked => game::PANE_CRACKED,
                PaneState::Broken => game::PANE_BROKEN,
            };
            let pane = match kind {
                PaneKind::Window => "window",
                PaneKind::Headlight => "headlight",
                PaneKind::TailLamp => "tail lamp",
            };
            (name, pane, position)
        }
        SimEvent::Part {
            kind,
            state,
            position,
            ..
        } => {
            let name = match state {
                PartState::Attached => return None,
                PartState::Loose => game::PART_LOOSE,
                PartState::Off => game::PART_OFF,
            };
            (name, kind.name(), position)
        }
    };
    Some(told)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use engine::module::app::{App, KeyPress};
    use engine::module::assets::Folders;
    #[cfg(feature = "editor")]
    use engine::module::fly_camera::FlyInput;
    use engine::module::hot_reload::{FileSet, WatchedFiles};
    use engine::module::level::Level;
    use engine::module::obstacle::ObstacleKind;
    use engine::module::scene::{Scene, SceneApp};
    use glam::Quat;
    use std::path::Path;

    /// The engine's scene with the cars, whose first one is of `car_type`.
    pub(crate) fn scene(assets: Option<PathBuf>, car_type: CarType) -> Scene {
        let cars = CarModule::open(assets, car_type);
        Scene::with_modules(vec![Box::new(cars)]).expect("the catalogs join")
    }

    /// `steps` steps with `input` in the driven car.
    pub(crate) fn drive(scene: &mut Scene, input: CarInput, steps: u32) {
        for _ in 0..steps {
            let (cars, _) = scene.module_mut::<CarModule>().expect("there");
            cars.drive_driven(input);
            scene.advance();
        }
    }

    pub(crate) fn view(scene: &Scene) -> CarsView<'_> {
        let (cars, world) = scene.module::<CarModule>().expect("there");
        cars.view(world)
    }

    fn key(scene: &mut Scene, key: KeyCode, repeat: bool) -> Option<KeyAction> {
        let context = KeyContext {
            editing: false,
            repeat,
            selected: None,
        };
        let (cars, _) = scene.module_mut::<CarModule>().expect("there");
        cars.key(key, &context)
    }

    /// A sedan at 60 km/h towards `obstacle`, an object of a level file.
    fn towards(obstacle: &str) -> Scene {
        towards_at(60, obstacle)
    }

    fn towards_at(kmh: u16, obstacle: &str) -> Scene {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut scene = scene(None, CarType::SEDAN);
        scene.set_assets(Some(assets));
        let text = format!(
            r#"{{"version": 3, "objects": [{{"kind": "cars.car", "number": 1,
            "position": [0, 0.845, 0], "rotation": [0, 0, 0, 1],
            "properties": {{"type": "sedan", "driven": true, "speed_kmh": {kmh},
            "direction": "forward", "spin_dps": [0, 0, 0]}}}}, {obstacle}]}}"#
        );
        let level = Level::from_json(&text, scene.catalog()).expect("a level");
        scene.load(&level);
        scene.begin();
        scene
    }

    /// The hash of each step, and how far the body was pushed in at most.
    fn crash(scene: &mut Scene) -> (Vec<u64>, f32) {
        let hashes = (0..90)
            .map(|_| {
                scene.advance();
                scene.state_hash()
            })
            .collect();
        let view = view(scene);
        let car = view.cars().next().expect("there is one");
        let dented = car.body_dented().iter().zip(car.body_rest());
        let depth = dented.map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        (hashes, depth)
    }

    /// The sun, sky and fog of a level are looks alone.
    #[test]
    fn the_light_and_sky_of_a_level_change_no_state() {
        let hashes = |extra: &str| {
            let mut scene = scene(None, CarType::SEDAN);
            let text = format!(
                r#"{{"version": 3, {extra} "objects": [{{"kind": "cars.car", "number": 1,
                "position": [0, 0.845, 0], "rotation": [0, 0, 0, 1],
                "properties": {{"type": "sedan", "driven": true, "speed_kmh": 60,
                "direction": "forward", "spin_dps": [0, 0, 0]}}}},
                {{"kind": "wall", "number": 1, "position": [8, 1.5, 0],
                "rotation": [0, 0, 0, 1]}}]}}"#
            );
            let level = Level::from_json(&text, scene.catalog()).expect("a level");
            scene.load(&level);
            scene.begin();
            crash(&mut scene).0
        };
        let changed = r#""sun": {"azimuth_deg": 250, "elevation_deg": 8},
            "environment": {"sun_colour": [1, 0, 0], "sun_strength": 3, "zenith_colour": [0, 1, 0],
            "horizon_colour": [0, 0, 1], "ambient_colour": [0.2, 0.2, 0.2], "ambient_strength": 0,
            "fog": {"on": true, "start": 1, "end": 5}},"#;
        assert_eq!(hashes(""), hashes(changed));
    }

    #[test]
    fn a_car_under_a_wall_drives_as_one_on_its_own() {
        const WALL: &str = r#"{"kind": "wall", "number": 1, "position": [8, 1.5, 0],
            "rotation": [0, 0, 0, 1]}"#;
        let (flat, depth) = crash(&mut towards(WALL));
        let text = format!(
            r#"{{"version": 3, "objects": [{{"kind": "cars.car", "number": 1,
            "position": [0, 0.845, 0], "rotation": [0, 0, 0, 1], "parent": "wall 1",
            "properties": {{"type": "sedan", "driven": true, "speed_kmh": 60,
            "direction": "forward", "spin_dps": [0, 0, 0]}}}}, {WALL}]}}"#
        );
        let mut scene = towards(WALL);
        let level = Level::from_json(&text, scene.catalog()).expect("a level");
        assert_eq!(level.parents.len(), 1);
        scene.load(&level);
        scene.begin();
        let (under, under_depth) = crash(&mut scene);
        assert!(depth > 0.0);
        assert_eq!((under, under_depth), (flat, depth));
    }

    #[test]
    fn a_still_model_with_the_box_of_a_wall_is_hit_as_the_wall() {
        let half = ObstacleKind::Wall.prop().half_extents;
        let wall = format!(
            r#"{{"kind": "wall", "number": 1, "position": [9, {}, 0],
            "rotation": [0, 0, 0, 1]}}"#,
            half.y
        );
        let model = format!(
            r#"{{"kind": "model", "number": 1, "position": [9, {y}, 0],
            "rotation": [0, 0, 0, 1], "model": {{"path": "models/crate.glb",
            "min": [{}, {}, {}], "max": [{x}, {y}, {z}]}}}}"#,
            -half.x,
            -half.y,
            -half.z,
            x = half.x,
            y = half.y,
            z = half.z,
        );
        let (on_the_wall, depth) = crash(&mut towards(&wall));
        assert!(depth > 0.05, "{depth}");
        assert_eq!(crash(&mut towards(&model)).0, on_the_wall);
    }

    #[test]
    fn a_car_crumples_on_a_still_crate_of_any_collider_and_the_same_twice() {
        for collider in ["box", "hull", "mesh"] {
            let crate_at = format!(
                r#"{{"kind": "model", "number": 1, "position": [9, 1, 0],
                "rotation": [0, 0, 0, 1],
                "properties": {{"scale": 200, "collider": "{collider}"}},
                "model": {{"path": "models/crate.glb",
                "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]}}}}"#
            );
            let mut scene = towards(&crate_at);
            let solid = scene.world().solids()[0].collider();
            let shape = scene.world().physics.colliders[solid].shape();
            assert_eq!(shape.as_cuboid().is_some(), collider == "box", "{collider}");
            let (hashes, depth) = crash(&mut scene);
            assert!(depth > 0.05, "{collider}: {depth}");
            let x = view(&scene).cars().next().expect("there").pose().position.x;
            assert!(x < 8.0, "{collider}: the car is at {x}");
            assert_eq!(crash(&mut towards(&crate_at)).0, hashes, "{collider}");
            scene.reset();
            scene.begin();
            assert_eq!(crash(&mut scene).0, hashes, "{collider} after a restart");
        }
    }

    /// A car pushes a movable crate out of its way; neither is thrown about, at any speed,
    /// and the same happens twice and after a restart.
    #[test]
    fn a_car_pushes_a_movable_crate_the_same_twice() {
        let crate_at = r#"{"kind": "model", "number": 1, "position": [9, 0.5, 0],
            "rotation": [0, 0, 0, 1], "properties": {"motion": "movable"},
            "model": {"path": "models/crate.glb",
            "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]}}"#;
        for kmh in [60_u16, 150] {
            let mut scene = towards_at(kmh, crate_at);
            let id = scene.object("model 1").expect("there");
            assert!(scene.world().solids().is_empty());
            let mut fastest = 0.0_f32;
            let hashes: Vec<u64> = (0..90)
                .map(|_| {
                    scene.advance();
                    let body = scene.world().loose()[0].body();
                    let speed = scene.world().physics.bodies[body].linvel().length();
                    fastest = fastest.max(speed);
                    scene.state_hash()
                })
                .collect();
            let limit = f32::from(kmh) / 3.6;
            assert!(
                fastest > 0.5 * limit && fastest < 2.0 * limit,
                "{kmh}: {fastest}"
            );
            let pushed = scene.pose(id).expect("there").position;
            assert!(pushed.is_finite() && pushed.x > 12.0, "{kmh}: {pushed}");
            assert!((0.0..20.0).contains(&pushed.y), "{kmh}: {pushed}");
            let car = view(&scene).cars().next().expect("there").pose().position;
            assert!(car.is_finite() && car.x > 9.0, "{kmh}: the car is at {car}");
            assert_eq!(crash(&mut towards_at(kmh, crate_at)).0, hashes, "{kmh}");
            scene.reset();
            let back = scene.pose(id).expect("there").position;
            assert_eq!(back, Vec3::new(9.0, 0.5, 0.0));
            scene.begin();
            assert_eq!(crash(&mut scene).0, hashes, "{kmh} after a restart");
        }
    }

    #[test]
    fn tab_hands_the_driving_on_and_the_scene_keeps_the_rules_of_the_cars() {
        let mut scene = scene(None, CarType::SEDAN);
        assert!(key(&mut scene, KeyCode::Tab, false).is_some());
        assert!(key(&mut scene, KeyCode::Tab, true).is_none());
        let crossover = Value::Choice(CarType::CROSSOVER.index());
        let first = view(&scene).layout().cars[0].id.object();
        let at = Pose {
            position: Vec3::new(20.0, car::CAR_REST_HEIGHT, 0.0),
            rotation: Quat::IDENTITY,
        };
        let second = scene.add_object("cars.car", &[], at).expect("room");
        let Some(KeyAction::Set {
            id,
            property,
            value,
            undo_step: false,
        }) = key(&mut scene, KeyCode::Tab, false)
        else {
            panic!("Tab drives the next car");
        };
        assert_eq!(id, second);
        scene.set_value(id, property, value);
        assert_eq!(view(&scene).layout().driven.object(), second);
        // Another type: the number after those of that type.
        scene.set_value(second, "type", crossover);
        assert!(scene.object("crossover 1").is_some());
        // The driving goes on when the driven car is removed.
        assert!(scene.remove(second));
        assert_eq!(view(&scene).layout().driven.object(), first);
        assert!(!scene.remove(first), "the last car stays");
    }

    /// The program on the scene of the cars, without a window, renderer or files.
    fn app_with(hooks: Box<dyn CarHooks + Send>) -> SceneApp {
        let mut cars = CarModule::open(None, CarType::SEDAN);
        cars.set_hooks(hooks);
        let folders = Folders::default();
        SceneApp::open(&folders, vec![Box::new(cars)], None).expect("it opens")
    }

    fn app() -> SceneApp {
        app_with(Box::new(NoHooks))
    }

    /// What the window does with a press or release the UI did not take.
    fn send(app: &mut SceneApp, input: &mut Input, key: KeyCode, pressed: bool) -> Option<String> {
        let press = KeyPress {
            key,
            pressed,
            repeat: false,
        };
        if app.holds_key(press, input) {
            input.set(key, pressed);
        }
        app.key(press, input)
    }

    fn tap(app: &mut SceneApp, input: &mut Input, key: KeyCode) -> Option<String> {
        let status = send(app, input, key, true);
        send(app, input, key, false);
        status
    }

    #[test]
    fn either_key_of_a_pair_holds_the_control() {
        let mut input = Input::new(app().bindings());
        input.set(KeyCode::KeyW, true);
        input.set(KeyCode::ArrowUp, true);
        input.set(KeyCode::KeyW, false);
        input.set(KeyCode::KeyQ, true);
        assert_eq!(
            car_input(&input),
            CarInput {
                throttle: true,
                ..CarInput::default()
            }
        );
        input.set(KeyCode::ArrowUp, false);
        assert_eq!(car_input(&input), CarInput::default());
    }

    #[cfg(feature = "editor")]
    #[test]
    fn e_toggles_edit_mode_and_r_restarts_without_a_status() {
        let mut app = app();
        let mut input = Input::new(app.bindings());
        assert!(!app.ui_takes_keys());
        let status = tap(&mut app, &mut input, KeyCode::KeyE).expect("a status");
        assert!(status.starts_with("EDIT"), "{status}");
        assert!(app.ui_takes_keys());
        let restarts = app.scene().restarts();
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyR), None);
        assert!(app.scene().restarts() > restarts);
        let status = tap(&mut app, &mut input, KeyCode::KeyE).expect("a status");
        assert!(status.starts_with("RUN"), "{status}");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn keys_without_a_meaning_and_releases_give_no_status() {
        let mut app = app();
        let mut input = Input::new(app.bindings());
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyW), None);
        // An arrow is an editor command in edit mode only.
        assert_eq!(tap(&mut app, &mut input, KeyCode::ArrowUp), None);
        assert_eq!(send(&mut app, &mut input, KeyCode::KeyE, false), None);
        assert!(!app.ui_takes_keys());
        // The launch keys work in both.
        let status = tap(&mut app, &mut input, KeyCode::Equal).expect("a status");
        assert!(status.contains("launch 10 km/h"), "{status}");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_shortcut_marks_ctrl_and_ctrl_s_is_not_held_in_edit_mode() {
        let mut app = app();
        let mut input = Input::new(app.bindings());
        tap(&mut app, &mut input, KeyCode::KeyE);
        send(&mut app, &mut input, KeyCode::ControlLeft, true);
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(!FlyInput::held(&input).back);
        assert_eq!(input.ctrl_alone_for(), None);
        send(&mut app, &mut input, KeyCode::KeyS, false);
        send(&mut app, &mut input, KeyCode::ControlLeft, false);
        // Without Ctrl, and in run mode with it, S is held as usual.
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(FlyInput::held(&input).back);
        send(&mut app, &mut input, KeyCode::KeyS, false);
        tap(&mut app, &mut input, KeyCode::KeyE);
        send(&mut app, &mut input, KeyCode::ControlLeft, true);
        send(&mut app, &mut input, KeyCode::KeyS, true);
        assert!(input.down(REVERSE));
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_step_is_paused_in_edit_mode() {
        let mut app = app();
        let mut input = Input::new(app.bindings());
        let start = app.scene().state_hash();
        app.step(&input);
        let stepped = app.scene().state_hash();
        assert_ne!(stepped, start);
        tap(&mut app, &mut input, KeyCode::KeyE);
        app.step(&input);
        app.scripted_step(1);
        assert_eq!(app.scene().state_hash(), stepped);
    }

    #[cfg(not(feature = "editor"))]
    #[test]
    fn without_the_editor_r_restarts_and_e_does_nothing() {
        let mut app = app();
        let mut input = Input::new(app.bindings());
        let restarts = app.scene().restarts();
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyE), None);
        assert_eq!(app.scene().restarts(), restarts);
        assert_eq!(tap(&mut app, &mut input, KeyCode::KeyR), None);
        assert_eq!(app.scene().restarts(), restarts + 1);
        assert_eq!(app.status(), None);
    }

    /// Keeps the keys it is told of.
    struct Keys(std::sync::Arc<Mutex<Vec<KeyCode>>>);

    impl CarHooks for Keys {
        fn key_pressed(&mut self, key: KeyCode) {
            self.0.lock().expect("not poisoned").push(key);
        }
    }

    #[test]
    fn the_hooks_hear_of_every_press_but_a_restart() {
        let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
        let mut app = app_with(Box::new(Keys(heard.clone())));
        let mut input = Input::new(app.bindings());
        for key in [KeyCode::KeyW, KeyCode::KeyR, KeyCode::Enter] {
            tap(&mut app, &mut input, key);
        }
        let heard = heard.lock().expect("not poisoned");
        assert_eq!(*heard, [KeyCode::KeyW, KeyCode::Enter]);
    }

    #[test]
    fn the_car_data_files_are_watched_by_type() {
        let list = app().watch_list();
        assert_eq!(
            list.shaders,
            [
                "scene.wgsl",
                "car.wgsl",
                "model.wgsl",
                "skinned.wgsl",
                "skinned_storage.wgsl",
                "skinned_uniform.wgsl",
                "particle.wgsl",
                "post.wgsl",
            ]
        );
        let files = WatchedFiles::new(Path::new("assets"), &list);
        for (index, car_type) in CarType::all().enumerate() {
            let path = Path::new("assets").join(car_type.data_file());
            assert_eq!(files.classify_path(&path).files, FileSet::one(index));
        }
    }

    #[test]
    fn measurements_name_the_cars() {
        let mut report = RunReport {
            measurements: app().take_measurements(),
            ..RunReport::default()
        };
        let measured = CarMeasurements::take(&mut report).expect("of the cars");
        assert_eq!(measured.car_names.len(), 1);
    }
}
