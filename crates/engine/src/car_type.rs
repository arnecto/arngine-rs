//! The types of car (spec section 3.12): a code table of what differs between them. A type
//! has one name, used as the scene file's `"type"`, the `--car-type` value and the stem of
//! its files (`assets/models/<name>.glb`, `assets/cars/<name>.json`). No window, GPU or
//! physics library.

use glam::Vec3;

use crate::car::CAR_REST_HEIGHT;
use crate::car_body::{self, Profile};
use crate::crease::{CROSSOVER_FOLDS, CreaseSet, SEDAN_FOLDS};
use crate::panels::Bands;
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

    /// Where the panels of the type's `Body` node lie (`panels`).
    pub fn panels(self) -> &'static Bands {
        match self {
            Self::Sedan => &SEDAN_PANELS,
            Self::Crossover => &CROSSOVER_PANELS,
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

/// The panel bands of the sedan, from `make_sedan.py`: the cowl and the windscreen's top
/// from its `cowl` and `wind_top` keys (window base and centre line), the roof's rear from
/// `quarter` (the rear window's foot at the centre line), the rear end from `post_r`; the
/// rear end reaches up to the boot lid's deck.
const SEDAN_PANELS: Bands = Bands {
    floor_edge: &[
        (-2.22, 0.31),
        (-2.1, 0.27),
        (-1.9, 0.23),
        (0.0, 0.20),
        (1.9, 0.21),
        (2.12, 0.215),
        (2.22, 0.23),
    ],
    window_base: &[
        (-2.22, 0.855),
        (-2.1, 0.875),
        (-1.9, 0.97),
        (-1.7, 1.045),
        (-1.3, 1.07),
        (-1.0, 1.06),
        (-0.2, 1.025),
        (0.5, 1.0),
        (1.0, 0.985),
        (1.41, 0.93),
        (1.6, 0.885),
        (1.85, 0.775),
        (2.0, 0.69),
        (2.12, 0.635),
        (2.22, 0.62),
    ],
    roof_rail: &[
        (-2.22, 1.025),
        (-2.15, 1.055),
        (-1.83, 1.10),
        (-1.55, 1.155),
        (-1.24, 1.265),
        (-1.0, 1.355),
        (-0.65, 1.415),
        (-0.2, 1.425),
        (0.25, 1.37),
        (0.62, 1.215),
        (1.0, 1.035),
        (1.41, 0.965),
        (1.79, 0.875),
        (2.0, 0.815),
        (2.12, 0.775),
        (2.22, 0.755),
    ],
    rail_half_width: &[
        (-2.22, 0.545),
        (-2.0, 0.635),
        (-1.55, 0.665),
        (-1.25, 0.60),
        (-1.0, 0.575),
        (0.25, 0.59),
        (0.62, 0.66),
        (1.0, 0.755),
        (1.6, 0.70),
        (1.9, 0.625),
        (2.1, 0.53),
        (2.22, 0.455),
    ],
    cowl_x: 0.975,
    cowl_top_x: 1.225,
    wind_top_x: 0.43,
    roof_rear_x: -1.13,
    post_r_x: -1.85,
    rear_end_below_window: false,
};

/// The panel bands of the crossover, from `make_crossover.py`: the same keys as the
/// sedan's. Its roof runs back to the tailgate (the top behind `end_r` is the tailgate's
/// lip, the `Trunk` node), and the tailgate stands upright between the D pillars, so the
/// rear end stops at the window base.
const CROSSOVER_PANELS: Bands = Bands {
    floor_edge: &[
        (-2.25, 0.34),
        (-2.15, 0.315),
        (-1.9, 0.275),
        (0.0, 0.26),
        (1.9, 0.265),
        (2.15, 0.29),
        (2.25, 0.31),
    ],
    window_base: &[
        (-2.25, 1.12),
        (-2.15, 1.13),
        (-1.9, 1.16),
        (-1.5, 1.175),
        (-1.0, 1.17),
        (0.0, 1.145),
        (0.8, 1.115),
        (1.0, 1.10),
        (1.15, 1.08),
        (1.4, 1.035),
        (1.7, 0.985),
        (2.0, 0.935),
        (2.15, 0.91),
        (2.25, 0.90),
    ],
    roof_rail: &[
        (-2.25, 1.52),
        (-2.1, 1.54),
        (-1.9, 1.555),
        (-1.6, 1.565),
        (-1.0, 1.57),
        (0.0, 1.565),
        (0.14, 1.56),
        (0.35, 1.505),
        (0.6, 1.40),
        (0.8, 1.29),
        (0.97, 1.17),
        (1.15, 1.14),
        (1.4, 1.11),
        (1.8, 1.075),
        (2.1, 1.03),
        (2.25, 1.005),
    ],
    rail_half_width: &[
        (-2.25, 0.60),
        (-2.05, 0.655),
        (-1.6, 0.695),
        (-1.0, 0.70),
        (0.1, 0.70),
        (0.5, 0.735),
        (0.9, 0.775),
        (1.1, 0.785),
        (1.4, 0.77),
        (1.8, 0.735),
        (2.1, 0.68),
        (2.25, 0.64),
    ],
    cowl_x: 0.97,
    cowl_top_x: 1.15,
    wind_top_x: 0.27,
    roof_rear_x: -2.3,
    post_r_x: -1.82,
    rear_end_below_window: true,
};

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
