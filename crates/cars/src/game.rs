//! What a game gets of the cars, besides the engine's own API: `Cars` for `Program::module`, the
//! names of their events, and methods for the contexts of a game, which it imports from
//! here. The rest of the crate is not meant for games.

use crate::car_app::CarApp;
use engine::module::game::{Context, stage, stage_mut};
use engine::{Error, ObjectId, Pose, Setup, Tick};

pub use crate::car_app::Cars;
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

const NOT_CARS: &str = "the game does not run on the cars";

impl CarSetup for Setup<'_> {
    fn add_car(&mut self, name: &str, pose: Pose) -> Result<ObjectId, Error> {
        let app = stage_mut::<CarApp>(self).ok_or(NOT_CARS)?;
        Ok(app.add_named_car(name, pose)?)
    }
}

impl CarCommands for Tick<'_> {
    fn drive(&mut self, car: ObjectId, input: CarInput) -> bool {
        stage_mut::<CarApp>(self).is_some_and(|app| app.drive(car, input))
    }
}

impl<C: Context> CarQueries for C {
    fn cars(&self) -> Vec<ObjectId> {
        let cars = stage::<CarApp>(self).map(|app| app.sim().layout().cars.iter());
        let ids = cars.into_iter().flatten().map(|car| car.id.object());
        ids.collect()
    }

    fn driven_car(&self) -> Option<ObjectId> {
        let layout = stage::<CarApp>(self)?.sim().layout();
        Some(layout.driven.object())
    }

    fn car_speed(&self, car: ObjectId) -> Option<f32> {
        let sim = stage::<CarApp>(self)?.sim();
        let car = sim.cars().nth(sim.index_of_object(car)?)?;
        Some(car.drive_status().forward_speed)
    }
}
