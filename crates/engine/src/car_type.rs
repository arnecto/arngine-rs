//! The types of car (spec section 3.12): a code table of what differs between them. A type
//! has one name, used as the scene file's `"type"`, the `--car-type` value and the stem of
//! its files (`assets/models/<name>.glb`, `assets/cars/<name>.json`). No window, GPU or
//! physics library.

use glam::Vec3;

use crate::car::CAR_REST_HEIGHT;
use crate::car_body::{self, Profile};
use crate::crease::{CROSSOVER_FOLDS, CreaseSet, SEDAN_FOLDS};
use crate::side_crease::SideBands;

/// A kind of car that can be put in the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CarType {
    #[default]
    Sedan,
    Crossover,
}

impl CarType {
    /// Every type, in the order of the type selector.
    pub const ALL: [Self; 2] = [Self::Sedan, Self::Crossover];

    /// The scene key, the command-line value and the file stem: lower-case ASCII.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sedan => "sedan",
            Self::Crossover => "crossover",
        }
    }

    /// The name for the user interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sedan => "Sedan",
            Self::Crossover => "Crossover",
        }
    }

    /// The type called `name` (as `name` returns it), if there is one.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The names of all types, for messages: `sedan, crossover`.
    pub fn names() -> String {
        let names: Vec<&str> = Self::ALL.iter().map(|t| t.name()).collect();
        names.join(", ")
    }

    /// Position in `ALL`.
    pub fn index(self) -> usize {
        match self {
            Self::Sedan => 0,
            Self::Crossover => 1,
        }
    }

    /// Path of the model below the assets directory.
    pub fn model_file(self) -> String {
        format!("models/{}.glb", self.name())
    }

    /// Path of the car data file below the assets directory.
    pub fn data_file(self) -> String {
        format!("cars/{}.json", self.name())
    }

    /// The shape the collision hulls are cut from when the type's model is loaded.
    pub fn profile(self) -> &'static Profile {
        match self {
            Self::Sedan => &car_body::SEDAN,
            Self::Crossover => &car_body::CROSSOVER,
        }
    }

    /// The authored fold lines of the hood, boot lid and roof (`crease`) of this type's body.
    pub fn folds(self) -> &'static CreaseSet {
        match self {
            Self::Sedan => &SEDAN_FOLDS,
            Self::Crossover => &CROSSOVER_FOLDS,
        }
    }

    /// The heights that bound the folds of this type's sides (`side_crease`).
    pub fn side_bands(self) -> SideBands {
        match self {
            Self::Sedan => SideBands::SEDAN,
            Self::Crossover => SideBands::CROSSOVER,
        }
    }

    /// The box used to pick the car and to keep it above the ground, as minimum and
    /// maximum corner in the car frame: the body and its wheels as they stand at rest.
    pub fn bounds(self) -> [Vec3; 2] {
        match self {
            Self::Sedan => [
                Vec3::new(-2.25, -CAR_REST_HEIGHT, -0.93),
                Vec3::new(2.25, 0.65, 0.93),
            ],
            // The top is the roof rails, the front the nose.
            Self::Crossover => [
                Vec3::new(-2.25, -CAR_REST_HEIGHT, -0.93),
                Vec3::new(2.31, 0.85, 0.93),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_files_follow_the_name() {
        for t in CarType::ALL {
            assert_eq!(CarType::from_name(t.name()), Some(t));
            assert_eq!(CarType::ALL[t.index()], t);
            assert_eq!(t.model_file(), format!("models/{}.glb", t.name()));
            assert_eq!(t.data_file(), format!("cars/{}.json", t.name()));
            assert!(t.name().chars().all(|c| c.is_ascii_lowercase()));
        }
        assert_eq!(CarType::from_name("Sedan"), None);
        assert_eq!(CarType::from_name("suv"), None);
        assert_eq!(CarType::default(), CarType::Sedan);
        assert_eq!(CarType::names(), "sedan, crossover");
    }
}
