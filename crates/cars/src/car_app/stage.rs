//! The car scene as what games are played on (`engine::module::game`). A game drives the
//! cars; everything else of the scene, its renderer, editor and reloading, is `CarApp`'s.

use std::path::Path;

use glam::Vec3;

use super::CarApp;
#[cfg(feature = "editor")]
use super::{Editor, SceneFiles};
use crate::breakage::{PaneKind, PaneState};
use crate::car::MAX_CARS;
use crate::car::{CarSim, SimEvent};
use crate::car_list;
use crate::car_model;
use crate::car_params::CarFiles;
use crate::car_type::CarType;
use crate::game;
use crate::hooks::NoHooks;
use crate::parts::PartState;
use crate::scene_file;
use crate::vehicle::CarInput;
use engine::ModuleEvent;
use engine::module::assets::Folders;
use engine::module::base::Pose;
use engine::module::game::{Module, Opened, Stage};
use engine::module::gpu::Gpu;
use engine::module::world::{ObjectId, World};

/// The cars, for `Program::module`. Without a level the scene is the default one.
///
/// A list of cars that cannot be read (`assets/car_list.json`) is reported, and the built-in
/// one is used. That is for a game of one player. A run that several players share must not
/// start then, because their cars could differ; when there are such runs, the program is to
/// read the list with `CarList::load`, compare `CarList::fingerprint` with the others and
/// stop on an error. One process has one list: a second game in it must have the same.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cars(());

impl Cars {
    pub fn new() -> Self {
        Self(())
    }
}

impl Module for Cars {
    fn open(self: Box<Self>, folders: &Folders) -> Result<Opened, String> {
        let assets = folders.assets.as_deref();
        if let Some(error) = car_list::install_from(assets) {
            eprintln!("error: {error}");
        }
        let car_type = CarType::default();
        let model = assets.map(|dir| dir.join(car_type.model_file()));
        let (mut sim, error, _) =
            car_model::sim_with_model_or_fallback_timed(car_type, model.as_deref());
        if let Some(error) = error {
            eprintln!("error: {error}; using the generated car body");
        }
        let car_files = CarFiles::start(folders.assets.clone(), &mut sim);
        for status in car_files.statuses().iter().filter(|status| status.error) {
            eprintln!("error: {}", status.text);
        }
        let app = CarApp::new(sim, None, car_files, Box::new(NoHooks), folders);
        Ok(Opened::Stage(Box::new(app)))
    }
}

impl CarApp {
    pub(crate) fn sim(&self) -> &CarSim {
        &self.sim
    }

    /// Drives a car in the coming step; returns whether there is one with this id.
    pub(crate) fn drive(&mut self, id: ObjectId, input: CarInput) -> bool {
        let index = self.sim.index_of_object(id);
        let command = index.and_then(|index| self.commands.get_mut(index));
        command.is_some_and(|command| {
            *command = Some(input);
            true
        })
    }

    /// Adds a car of the type called `name` to the scene and its layout.
    pub(crate) fn add_named_car(&mut self, name: &str, pose: Pose) -> Result<ObjectId, String> {
        let car_type = CarType::from_name(name).ok_or_else(|| {
            let known = CarType::names();
            format!("there is no car \"{name}\" (the cars are {known})")
        })?;
        if !pose.position.is_finite() || !pose.rotation.is_normalized() {
            return Err(format!("car \"{name}\": this is no place: {pose:?}"));
        }
        self.library
            .provide(&mut self.sim, [car_type], &self.car_files);
        let index = self.sim.add_car(car_type, pose);
        let index = index.map_err(|error| error.to_string())?;
        Ok(self.sim.layout().cars[index].id.object())
    }
}

impl Stage for CarApp {
    /// As the program starts a scene: the cars are launched as the level says.
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let scene = scene_file::load_file(path).map_err(|error| error.to_string())?;
        if let Some(warning) = scene.unknown.warning() {
            eprintln!("warning: level {}: {warning}", path.display());
        }
        let types = scene.cars.iter().map(|car| car.car_type);
        self.library.provide(&mut self.sim, types, &self.car_files);
        scene.start(&mut self.sim);
        self.commands = [None; MAX_CARS];
        self.level_launches = true;
        self.sun = scene.sun;
        if let Some(renderer) = &mut self.renderer {
            *renderer.sun_mut() = scene.sun;
        }
        #[cfg(feature = "editor")]
        {
            self.editor = Editor::default();
            self.files = SceneFiles::new(self.scenes.clone(), Some(path), &self.sim, scene.sun);
        }
        Ok(())
    }

    /// The layout anew; the cars of a level are launched as `load` launches them.
    fn restart(&mut self) {
        self.commands = [None; MAX_CARS];
        self.sim.reset();
        if self.level_launches {
            self.sim.launch_all();
        }
    }

    fn world(&self) -> &World {
        self.sim.world()
    }

    fn object(&self, name: &str) -> Option<ObjectId> {
        let layout = self.sim.layout();
        let car = layout.cars.iter().find(|car| {
            let rest = name.strip_prefix(car.car_type.name());
            let number = rest.and_then(|rest| rest.strip_prefix(' '));
            number.and_then(|number| number.parse().ok()) == Some(car.number)
        });
        car.map(|car| car.id.object())
            .or_else(|| layout.obstacles.find(name))
    }

    fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.sim.pose_of_object(id)
    }

    /// The cars. Parts that came off are not objects of the level.
    fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3)) {
        for (spawn, car) in self.sim.layout().cars.iter().zip(self.sim.cars()) {
            each(spawn.id.object(), car.pose().position);
        }
    }

    fn advance(&mut self) {
        let commands = std::mem::take(&mut self.commands);
        self.sim.step_inputs(commands);
        self.after_step();
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        for event in self.sim.step_events() {
            if let Some(event) = module_event(&self.sim, event) {
                each(event);
            }
        }
    }

    fn restarts(&self) -> u64 {
        self.sim.restarts()
    }

    fn editing(&self) -> bool {
        CarApp::editing(self)
    }

    fn follow(&mut self, id: Option<ObjectId>) {
        if let Some(renderer) = &mut self.renderer {
            renderer.set_follow(id);
        }
    }

    fn view(&self) -> Option<(Vec3, Vec3)> {
        self.renderer.as_ref()?.last_view()
    }

    fn gpu(&self) -> Option<&Gpu> {
        self.renderer.as_ref().map(|renderer| renderer.gpu())
    }

    fn state_hash(&self) -> u64 {
        self.sim.state_hash()
    }
}

/// An event of the simulation as a game gets it (`game` has the names); `None` for one that
/// says that nothing is broken.
fn module_event(sim: &CarSim, event: &SimEvent) -> Option<ModuleEvent> {
    let object = |car: usize| sim.layout().cars.get(car).map(|car| car.id.object());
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
mod tests {
    use super::*;
    use engine::{Error, Event, Game, Headless, Program, Setup, Tick};
    use std::path::PathBuf;

    #[derive(Default)]
    struct Watcher {
        parts: Vec<ModuleEvent>,
        impacts: Vec<ModuleEvent>,
        player: Option<ObjectId>,
    }

    impl Game for Watcher {
        fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
            cx.level("test-two-head-on")
        }

        fn start(&mut self, cx: &mut Tick) {
            self.player = cx.object("sedan 1");
        }

        fn event(&mut self, _cx: &mut Tick, event: Event) {
            match event {
                Event::Module(event) if event.name == game::IMPACT => self.impacts.push(event),
                Event::Module(event) => self.parts.push(event),
                _ => {}
            }
        }
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn watched(steps: u32) -> Headless<Watcher> {
        let program = Program::new("Watch")
            .module(Cars::new())
            .assets(root().join("assets"));
        let mut game = program.headless(Watcher::default()).expect("it loads");
        game.steps(steps);
        game
    }

    /// Without commands the cars coast, as a scene without a driver does.
    #[test]
    fn a_game_runs_the_same_simulation_and_hears_of_both_cars() {
        let game = watched(120);
        let scene = scene_file::load_file(&root().join("scenes/test-two-head-on.json"));
        let scene = scene.expect("a good scene");
        let folders = Folders::beside(root().join("assets"));
        let opened = Box::new(Cars::new()).open(&folders).expect("it opens");
        let Opened::Stage(mut stage) = opened else {
            panic!("the cars have a program of their own");
        };
        let app: &mut dyn std::any::Any = &mut *stage;
        let app = app.downcast_mut::<CarApp>().expect("the car scene");
        let types = scene.cars.iter().map(|car| car.car_type);
        app.library.provide(&mut app.sim, types, &app.car_files);
        scene.start(&mut app.sim);
        for _ in 0..120 {
            app.sim.step_inputs([None; crate::car::MAX_CARS]);
        }
        assert_eq!(game.state_hash(), app.sim.state_hash());
        // Each car hit the other one.
        let watcher = game.game();
        let ids: Vec<_> = app.sim.layout().cars.iter().map(|c| c.number).collect();
        assert_eq!(ids.len(), 2);
        let first = watcher.impacts.iter().find(|hit| {
            hit.other.is_some_and(|other| other != ObjectId::GROUND) && hit.amount > 5.0
        });
        let first = first.expect("they met");
        let back = watcher
            .impacts
            .iter()
            .find(|hit| Some(hit.object) == first.other && hit.other == Some(first.object));
        assert!(back.is_some(), "{:?}", watcher.impacts);
        assert!(!watcher.parts.is_empty());
        let named = |e: &ModuleEvent| e.name.starts_with("cars.") && !e.part.is_empty();
        assert!(watcher.parts.iter().all(named), "{:?}", watcher.parts);
    }

    /// What the physics world holds does not grow with the levels that have been.
    #[test]
    fn a_change_of_level_and_a_restart_free_the_old_world() {
        let folders = Folders::beside(root().join("assets"));
        let open = || match Box::new(Cars::new()).open(&folders).expect("it opens") {
            Opened::Stage(stage) => stage,
            Opened::Scene(_) => panic!("the cars have a program of their own"),
        };
        let held = |stage: &dyn Stage| {
            let physics = &stage.world().physics;
            (physics.bodies.len(), physics.colliders.len())
        };
        let level = |name: &str| root().join(format!("scenes/{name}.json"));
        let load = |stage: &mut dyn Stage, name| stage.load(&level(name)).expect("a good scene");
        let mut fresh = open();
        load(&mut *fresh, "test-thin-side");
        let mut stage = open();
        load(&mut *stage, "test-four-idle");
        stage.advance();
        let four = held(&*stage);
        for _ in 0..3 {
            load(&mut *stage, "test-thin-side");
            stage.advance();
            assert_eq!(held(&*stage), held(&*fresh));
            stage.restart();
            assert_eq!(held(&*stage), held(&*fresh));
            load(&mut *stage, "test-four-idle");
            assert_eq!(held(&*stage), four);
        }
        assert!(four.0 > held(&*fresh).0);
    }

    #[test]
    fn cars_are_added_and_driven_by_name() {
        let folders = Folders::beside(root().join("assets"));
        let opened = Box::new(Cars::new()).open(&folders).expect("it opens");
        let Opened::Stage(mut stage) = opened else {
            panic!("the cars have a program of their own");
        };
        let app: &mut dyn std::any::Any = &mut *stage;
        let app = app.downcast_mut::<CarApp>().expect("the car scene");
        let beside = Pose {
            position: crate::car::CAR_START + Vec3::Z * 10.0,
            rotation: glam::Quat::IDENTITY,
        };
        let error = app.add_named_car("tractor", beside).expect_err("unknown");
        assert!(error.contains("sedan, crossover"), "{error}");
        let nowhere = Pose {
            position: Vec3::NAN,
            ..beside
        };
        assert!(app.add_named_car("sedan", nowhere).is_err());
        let added = app
            .add_named_car("crossover", beside)
            .expect("there is room");
        assert_eq!(app.object("crossover 1"), Some(added));
        assert_eq!(
            app.object("wall 1"),
            Some(crate::car::DEFAULT_WALL.object())
        );
        assert_eq!(app.object("crossover 2"), None);
        assert!(!app.drive(ObjectId::GROUND, CarInput::default()));
        let gas = CarInput {
            throttle: true,
            ..CarInput::default()
        };
        for _ in 0..60 {
            assert!(app.drive(added, gas));
            Stage::advance(app);
        }
        let speed = |app: &CarApp, index| {
            let mut cars = app.sim.cars();
            cars.nth(index).expect("a car").drive_status().forward_speed
        };
        assert!(speed(app, 1) > 2.0 && speed(app, 0).abs() < 0.1);
        // The command was for one step only.
        Stage::advance(app);
        assert_eq!(
            app.sim
                .cars()
                .nth(1)
                .map(|c| c.drive_status().input.throttle),
            Some(false)
        );
    }
}
