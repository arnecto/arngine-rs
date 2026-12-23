//! A third car added by the list alone, made of an existing shape set. The list is fixed
//! for the life of a process, so this is a test binary of its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cars::car::{CAR_START, CarSim, scripted_input};
use cars::car_list::{self, CarList};
use cars::car_model::{self, CarLibrary};
use cars::car_objects;
use cars::car_params::CarFiles;
use cars::car_type::CarType;
use cars::scene_file::SceneData;
use engine::module::base::Pose;
use engine::module::object::Values;
use engine::module::sun::Sun;
use glam::{Quat, Vec3};

const LIST: &str = r#"{"version": 1, "cars": [
    {"name": "sedan", "label": "Sedan", "model": "sedan.glb", "data": "sedan.json", "shape": "sedan"},
    {"name": "crossover", "label": "Crossover", "model": "crossover.glb", "data": "crossover.json", "shape": "crossover"},
    {"name": "wagon", "label": "Wagon", "model": "crossover.glb", "data": "sedan.json", "shape": "crossover"}
]}"#;

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Every test of this binary installs the same list first.
fn wagon() -> CarType {
    // An error means another test was first, with the same list.
    let _ = car_list::install(CarList::from_json(LIST).expect("a good list"));
    CarType::from_name("wagon").expect("listed")
}

#[test]
fn a_third_car_loads_spawns_steps_and_round_trips_through_a_level() {
    let wagon = wagon();
    assert_eq!(CarType::names(), "sedan, crossover, wagon");
    assert_eq!((wagon.index(), wagon.label()), (2, "Wagon"));
    let addition = car_objects::catalog()
        .additions
        .iter()
        .find(|addition| addition.label == "Wagon")
        .expect("in the Add menu");
    let values = Values::new(addition.values.to_vec());
    assert_eq!(addition.kind, car_objects::car_kind().name);
    assert_eq!(car_objects::car_type(&values), wagon);

    let model = car_model::load(&assets().join(wagon.model_file()), wagon).expect("loads");
    let mut sim = CarSim::for_type(wagon, Some(Arc::new(model)));
    let files = CarFiles::start(Some(assets()), &mut sim);
    assert_eq!(files.statuses().len(), 3);
    assert!(files.statuses().iter().all(|status| !status.error));
    assert_eq!(*sim.params(), files.params(wagon));
    let mut library = CarLibrary::new(Some(assets()), &sim);
    library.provide(&mut sim, CarType::all(), &files);
    let beside = Pose {
        position: CAR_START + Vec3::new(0.0, 0.0, 10.0),
        rotation: Quat::IDENTITY,
    };
    assert_eq!(sim.add_car(CarType::default(), beside), Ok(1));
    let start = sim.state_hash();
    for tick in 0..120 {
        sim.step(scripted_input(tick));
    }
    assert_ne!(sim.state_hash(), start);
    assert_eq!(sim.car_name(0), "wagon 1");

    let scene = SceneData::capture(&sim, Sun::default());
    let text = scene.to_json().expect("writes");
    assert!(text.contains("\"wagon\""), "{text}");
    let back = SceneData::from_json(&text).expect("reads");
    assert_eq!(back, scene);
    assert_eq!(back.driven_type(), wagon);
}

#[test]
fn a_level_naming_a_car_that_is_not_listed_is_an_error() {
    wagon();
    let scene = SceneData::capture(&CarSim::new(), Sun::default());
    let text = scene.to_json().expect("writes");
    let unknown = text.replace("\"sedan\"", "\"truck\"");
    assert_ne!(unknown, text);
    let error = SceneData::from_json(&unknown).expect_err("must fail");
    assert!(error.to_string().contains("truck"), "{error}");
}
