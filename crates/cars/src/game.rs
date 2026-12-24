//! What a game gets of the cars, besides the engine's own API: `Cars` for `Program::module`, the
//! names of their events, and methods for the contexts of a game, which it imports from
//! here. The rest of the crate is not meant for games.

use crate::car::{MAX_CARS, TooManyCars};
use crate::car_list;
use crate::car_module::CarModule;
use crate::car_objects::{self, TYPE};
use crate::car_type::CarType;
use engine::module::assets::Folders;
use engine::module::game::{Context, Module, Opened, stage_mut};
use engine::module::object::Value;
use engine::module::scene::{SceneApp, module, module_mut};
use engine::{Error, ObjectId, Pose, Setup, Tick};

pub use crate::vehicle::CarInput;

/// A car began to touch something. `ModuleEvent::other` is the other car or the ground
/// (`ObjectId::GROUND`), or `None` for an obstacle; `amount` is the speed in m/s with which
/// they met. A hit between two cars gives one event for each.
pub const IMPACT: &str = "cars.impact";
/// A window cracked. `part` is `window`.
pub const PANE_CRACKED: &str = "cars.pane_cracked";
/// A window or lamp broke. `part` is `window`, `headlight` or `tail lamp`.
pub const PANE_BROKEN: &str = "cars.pane_broken";
/// A part hangs loose. `part` is its name, for example `left door` or `front bumper`.
pub const PART_LOOSE: &str = "cars.part_loose";
/// A part came off; `part` as for `PART_LOOSE`.
pub const PART_OFF: &str = "cars.part_off";

/// What a game can do with cars while it is loaded.
pub trait CarSetup {
    /// Adds a car with a name of the car list, for example "sedan", at rest, with the
    /// origin of the car at `pose`. It is part of the level from then on.
    fn add_car(&mut self, name: &str, pose: Pose) -> Result<ObjectId, Error>;
}

/// What a game can command cars to do.
pub trait CarCommands {
    /// What the driver of a car holds in the coming step. A car that is not driven rolls on
    /// and, once it is slow, stands on its handbrake. Returns whether this is a car.
    fn drive(&mut self, car: ObjectId, input: CarInput) -> bool;
}

/// What a game can ask about cars, in a step and while it draws.
pub trait CarQueries {
    /// The cars, in the order of the level.
    fn cars(&self) -> Vec<ObjectId>;

    /// The car that the level says is driven.
    fn driven_car(&self) -> Option<ObjectId>;

    /// Speed along the heading of a car in m/s, below 0 when it rolls backwards.
    fn car_speed(&self, car: ObjectId) -> Option<f32>;
}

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
        if let Some(error) = car_list::install_from(folders.assets.as_deref()) {
            eprintln!("error: {error}");
        }
        let cars = CarModule::open(folders.assets.clone(), CarType::default());
        for error in cars.file_errors() {
            eprintln!("error: {error}");
        }
        Ok(Opened::Scene(Box::new(cars)))
    }
}

const NOT_CARS: &str = "the game does not run on the cars";

impl CarSetup for Setup<'_> {
    fn add_car(&mut self, name: &str, pose: Pose) -> Result<ObjectId, Error> {
        let car_type = CarType::from_name(name).ok_or_else(|| {
            let known = CarType::names();
            format!("there is no car \"{name}\" (the cars are {known})")
        })?;
        if !pose.position.is_finite() || !pose.rotation.is_normalized() {
            return Err(format!("car \"{name}\": this is no place: {pose:?}").into());
        }
        let app = stage_mut::<SceneApp>(self).ok_or(NOT_CARS)?;
        let scene = app.scene_mut();
        if scene.module::<CarModule>().is_none() {
            return Err(NOT_CARS.into());
        }
        let values = [(TYPE, Value::Choice(car_type.index()))];
        let kind = car_objects::car_kind().name;
        let added = scene.add_object(kind, &values, pose);
        // The kind is there, so only the number of cars can be in the way.
        Ok(added.ok_or_else(|| TooManyCars.to_string())?)
    }
}

impl CarCommands for Tick<'_> {
    fn drive(&mut self, car: ObjectId, input: CarInput) -> bool {
        module_mut::<CarModule>(self).is_some_and(|(cars, _)| cars.drive_car(car, input))
    }
}

impl<C: Context> CarQueries for C {
    fn cars(&self) -> Vec<ObjectId> {
        let cars = module::<CarModule>(self).map(|(cars, world)| cars.layout(world));
        let cars = cars
            .into_iter()
            .flat_map(|layout| &layout.cars)
            .take(MAX_CARS);
        cars.map(|car| car.id.object()).collect()
    }

    fn driven_car(&self) -> Option<ObjectId> {
        let (cars, world) = module::<CarModule>(self)?;
        Some(cars.layout(world).driven.object())
    }

    fn car_speed(&self, car: ObjectId) -> Option<f32> {
        let (cars, world) = module::<CarModule>(self)?;
        let view = cars.view(world);
        let index = view
            .layout()
            .cars
            .iter()
            .position(|c| c.id.object() == car)?;
        let car = view.cars().nth(index)?;
        Some(car.drive_status().forward_speed)
    }
}

#[cfg(test)]
mod tests;
