use super::*;
use crate::car::{CAR_START, CarSim};
use crate::car_model::{self, CarLibrary};
use crate::car_params::CarFiles;
use crate::scene_file;
use engine::module::level;
use engine::module::scene::Scene;
use engine::module::world::World;
use engine::{Event, Game, Headless, ModelSpawn, ModuleEvent, Program, Quat, Tick, Vec3};
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Watcher {
    parts: Vec<ModuleEvent>,
    impacts: Vec<ModuleEvent>,
}

impl Game for Watcher {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("test-two-head-on")
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        match event {
            Event::Module(event) if event.name == IMPACT => self.impacts.push(event),
            Event::Module(event) => self.parts.push(event),
            _ => {}
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn program<G: Game>(game: G) -> Headless<G> {
    Program::new("Cars")
        .module(Cars::new())
        .assets(root().join("assets"))
        .headless(game)
        .expect("it loads")
}

/// The level in a simulation of the cars alone, as the car scene runs it.
fn simulated(level: &str) -> CarSim {
    let scene = scene_file::load_file(&root().join(format!("scenes/{level}.json")));
    let scene = scene.expect("a good scene");
    let assets = root().join("assets");
    let car_type = CarType::default();
    let model = assets.join(car_type.model_file());
    let (mut sim, error) = car_model::sim_with_model_or_fallback(car_type, Some(&model));
    assert_eq!(error, None);
    let files = CarFiles::start(Some(assets.clone()), &mut sim);
    let types = scene.cars.iter().map(|car| car.car_type);
    CarLibrary::new(Some(assets), &sim).provide(&mut sim, types, &files);
    scene.start(&mut sim);
    sim
}

/// Without commands the cars coast, as a scene without a driver does.
#[test]
fn a_game_runs_the_same_simulation_and_hears_of_both_cars() {
    let mut game = program(Watcher::default());
    game.steps(120);
    let mut sim = simulated("test-two-head-on");
    for _ in 0..120 {
        sim.step_inputs([None; MAX_CARS]);
    }
    assert_eq!(game.state_hash(), sim.state_hash());
    // Each car hit the other one.
    let watcher = game.game();
    assert_eq!(sim.layout().cars.len(), 2);
    let first = watcher
        .impacts
        .iter()
        .find(|hit| hit.other.is_some_and(|other| other != ObjectId::GROUND) && hit.amount > 5.0);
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
    let open = || {
        let cars = CarModule::open(Some(root().join("assets")), CarType::default());
        Scene::with_modules(vec![Box::new(cars)]).expect("the catalogs join")
    };
    let held = |world: &World| (world.physics.bodies.len(), world.physics.colliders.len());
    let load = |scene: &mut Scene, name: &str| {
        let path = root().join(format!("scenes/{name}.json"));
        scene.load(&level::load_file(&path, scene.catalog()).expect("a good scene"));
        scene.begin();
    };
    let mut fresh = open();
    load(&mut fresh, "test-thin-side");
    let mut scene = open();
    load(&mut scene, "test-four-idle");
    scene.advance();
    let four = held(scene.world());
    for _ in 0..3 {
        load(&mut scene, "test-thin-side");
        scene.advance();
        assert_eq!(held(scene.world()), held(fresh.world()));
        scene.reset();
        assert_eq!(held(scene.world()), held(fresh.world()));
        load(&mut scene, "test-four-idle");
        assert_eq!(held(scene.world()), four);
    }
    assert!(four.0 > held(fresh.world()).0);
}

/// Adds a car while it loads, and drives it in every step but the last.
#[derive(Default)]
struct Adds {
    added: Option<ObjectId>,
    steps: u32,
    speeds: [f32; 2],
    throttle: Option<bool>,
}

impl Game for Adds {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        let beside = Pose {
            position: CAR_START + Vec3::Z * 10.0,
            rotation: Quat::IDENTITY,
        };
        let error = cx.add_car("tractor", beside).expect_err("unknown");
        assert!(error.to_string().contains("sedan, crossover"), "{error}");
        let nowhere = Pose {
            position: Vec3::NAN,
            ..beside
        };
        assert!(cx.add_car("sedan", nowhere).is_err());
        self.added = Some(cx.add_car("crossover", beside)?);
        Ok(())
    }

    fn start(&mut self, cx: &mut Tick) {
        assert_eq!(cx.object("crossover 1"), self.added);
        assert!(cx.object("wall 1").is_some());
        assert_eq!(cx.object("crossover 2"), None);
        assert!(!cx.drive(ObjectId::GROUND, CarInput::default()));
    }

    fn tick(&mut self, cx: &mut Tick) {
        let Some(added) = self.added else {
            return;
        };
        self.steps += 1;
        if self.steps <= 60 {
            let gas = CarInput {
                throttle: true,
                ..CarInput::default()
            };
            assert!(cx.drive(added, gas));
        }
        let first = cx.cars()[0];
        self.speeds = [first, added].map(|car| cx.car_speed(car).expect("a car"));
        let (cars, world) = module::<CarModule>(cx).expect("the cars");
        let car = cars.view(world).cars().nth(1);
        self.throttle = car.map(|car| car.drive_status().input.throttle);
    }
}

#[test]
fn cars_are_added_and_driven_by_name() {
    let mut game = program(Adds::default());
    game.steps(61);
    let [first, added] = game.game().speeds;
    assert!(added > 2.0 && first.abs() < 0.1, "{first} {added}");
    // The command was for one step only.
    game.steps(2);
    assert_eq!(game.game().throttle, Some(false));
}

/// The engine's object API sees the cars: rays, velocity, contacts; it cannot take them
/// out or push them.
#[derive(Default)]
struct Objects {
    step: u32,
    contacts: Vec<Event>,
}

impl Game for Objects {
    fn event(&mut self, _cx: &mut Tick, event: Event) {
        if matches!(event, Event::ContactBegan { .. }) {
            self.contacts.push(event);
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        let car = cx.object("sedan 1").expect("the car of the module");
        if self.step == 0 {
            assert_eq!(cx.objects().next(), Some(car));
            assert!(cx.is_movable(car));
            assert!(cx.velocity(car).is_some());
            assert!(!cx.remove(car));
            assert!(!cx.apply_impulse(car, Vec3::X));
            let above = cx.pose(car).expect("there").position + Vec3::Y * 8.0;
            let hit = cx.ray(above, -Vec3::Y, 20.0, None).expect("the car");
            assert_eq!(hit.object, Some(car));
            let below = cx.ray(above, -Vec3::Y, 20.0, Some(car)).expect("ground");
            assert_eq!(below.object, None);
            let spawn = ModelSpawn {
                movable: true,
                ..ModelSpawn::at(Pose {
                    position: above - Vec3::Y * 5.0,
                    rotation: Quat::IDENTITY,
                })
            };
            cx.spawn("models/crate.glb", spawn).expect("spawned");
        }
        self.step += 1;
    }
}

#[test]
fn a_crate_dropped_on_a_car_is_a_contact_of_both() {
    let mut run = program(Objects::default());
    run.steps(120);
    let contacts = &run.game().contacts;
    let Some(&Event::ContactBegan { object, other }) = contacts.first() else {
        panic!("no contact: {contacts:?}");
    };
    // The car has the smaller id.
    assert!(other.is_some_and(|other| object < other), "{contacts:?}");
}
