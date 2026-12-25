//! The players of a scene with several drivers: what each holds in a tick, as one byte, and
//! which car each drives. A LAN game, an input log and a scripted run all step the scene
//! through `Players::step`, so that the same bytes give the same run (`docs/PLAN_NETWORK.md`,
//! section 3). What they step is a `Track`: the cars alone, or the scene of the window.

use std::fmt;

use crate::car::{CarSim, CarsView, MAX_CARS, scripted_input};
use crate::car_module::CarModule;
use crate::car_objects::DRIVEN;
use crate::vehicle::CarInput;
use engine::module::object::Value;
use engine::module::scene::SceneApp;

/// What one player does in one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerInput {
    pub car: CarInput,
    /// Start the scene again, before the tick. Only that of the first player counts: the
    /// host of a LAN game.
    pub restart: bool,
}

const THROTTLE: u8 = 1 << 0;
const REVERSE: u8 = 1 << 1;
const LEFT: u8 = 1 << 2;
const RIGHT: u8 = 1 << 3;
const HANDBRAKE: u8 = 1 << 4;
const RESTART: u8 = 1 << 5;

impl PlayerInput {
    /// Bit 0 throttle, 1 reverse, 2 left, 3 right, 4 handbrake, 5 restart; the others are 0.
    /// Input logs and packets hold these bytes, so the bits do not change.
    pub fn to_byte(self) -> u8 {
        let CarInput {
            throttle,
            reverse,
            left,
            right,
            handbrake,
        } = self.car;
        [
            (throttle, THROTTLE),
            (reverse, REVERSE),
            (left, LEFT),
            (right, RIGHT),
            (handbrake, HANDBRAKE),
            (self.restart, RESTART),
        ]
        .into_iter()
        .filter(|(held, _)| *held)
        .fold(0, |byte, (_, bit)| byte | bit)
    }

    /// `None` if a bit is set that means nothing.
    pub fn from_byte(byte: u8) -> Option<Self> {
        let has = |bit| byte & bit != 0;
        let input = Self {
            car: CarInput {
                throttle: has(THROTTLE),
                reverse: has(REVERSE),
                left: has(LEFT),
                right: has(RIGHT),
                handbrake: has(HANDBRAKE),
            },
            restart: has(RESTART),
        };
        (input.to_byte() == byte).then_some(input)
    }
}

/// Where players drive. The same scene gives the same run in each.
pub trait Track {
    /// The cars, to read.
    fn view(&self) -> CarsView<'_>;

    /// Puts everything back as the scene started (`SceneData::start`).
    fn restart(&mut self);

    /// Runs one step with the inputs of the cars, by their index; a car without one coasts.
    fn advance(&mut self, inputs: [Option<CarInput>; MAX_CARS]);

    /// Lets the user see and hear the car with this index. It is no part of the run.
    fn watch(&mut self, car: usize);

    /// A hash of what moves besides the cars, if there is something.
    fn hash_of_others(&self) -> Option<u64> {
        None
    }
}

impl Track for CarSim {
    fn view(&self) -> CarsView<'_> {
        self.into()
    }

    fn restart(&mut self) {
        self.reset();
        self.launch_all();
    }

    fn advance(&mut self, inputs: [Option<CarInput>; MAX_CARS]) {
        self.step_inputs(inputs);
    }

    fn watch(&mut self, car: usize) {
        self.set_driven(car);
    }
}

/// The engine's scene in its window, which has the cars.
pub struct SceneTrack(SceneApp);

impl SceneTrack {
    /// An error if the scene has no cars.
    pub fn new(app: SceneApp) -> Result<Self, String> {
        match app.scene().module::<CarModule>() {
            Some(_) => Ok(Self(app)),
            None => Err("the scene does not run on the cars".to_string()),
        }
    }

    pub fn app(&self) -> &SceneApp {
        &self.0
    }

    /// The program, to draw and to look around. Its scene changes only by the steps.
    pub fn app_mut(&mut self) -> &mut SceneApp {
        &mut self.0
    }

    fn module_mut(&mut self) -> &mut CarModule {
        let module = self.0.scene_mut().module_mut::<CarModule>();
        module
            .expect("checked by `new`; a scene keeps its modules")
            .0
    }
}

impl Track for SceneTrack {
    fn view(&self) -> CarsView<'_> {
        let module = self.0.scene().module::<CarModule>();
        let (module, world) = module.expect("checked by `new`; a scene keeps its modules");
        module.view(world)
    }

    fn restart(&mut self) {
        let scene = self.0.scene_mut();
        scene.reset();
        scene.begin();
    }

    fn advance(&mut self, inputs: [Option<CarInput>; MAX_CARS]) {
        self.module_mut().drive_all(inputs);
        self.0.scene_mut().advance();
    }

    fn watch(&mut self, car: usize) {
        let cars = &self.view().layout().cars;
        if let Some(id) = cars.get(car).map(|car| car.id.object()) {
            // The layout of the scene has it as well, so a restart keeps it.
            let scene = self.0.scene_mut();
            scene.set_value(id, DRIVEN, Value::Flag(true));
        }
    }

    fn hash_of_others(&self) -> Option<u64> {
        let scene = self.0.scene();
        (!scene.world().loose().is_empty()).then(|| scene.state_hash())
    }
}

/// Which car each player drives, for one scene. The cars without a player coast.
///
/// The driven car of the scene (`CarSim::set_driven`) is only the one that is seen and
/// heard; it has no part in this and may differ from one computer to the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Players {
    /// By player, an index into the cars of the scene.
    cars: Vec<usize>,
}

/// Players that a scene has no cars for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayersError {
    Count { players: usize, cars: usize },
    NoSuchCar(usize),
    SameCar(usize),
}

impl fmt::Display for PlayersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count { players: 0, .. } => write!(f, "there is no player"),
            Self::Count { players, cars } => {
                write!(
                    f,
                    "{players} players need as many cars, the scene has {cars}"
                )
            }
            Self::NoSuchCar(index) => write!(f, "the scene has no car {}", index + 1),
            Self::SameCar(index) => write!(f, "two players have car {}", index + 1),
        }
    }
}

impl std::error::Error for PlayersError {}

impl Players {
    /// `count` players in `cars`: the first in the driven car, the others in the
    /// rest in their order.
    pub fn of<'a>(cars: impl Into<CarsView<'a>>, count: usize) -> Result<Self, PlayersError> {
        let all = cars.into();
        let driven = all.driven_index();
        let others = (0..all.car_count()).filter(|&index| index != driven);
        let cars: Vec<usize> = std::iter::once(driven).chain(others).take(count).collect();
        if cars.len() != count {
            return Err(PlayersError::Count {
                players: count,
                cars: all.car_count(),
            });
        }
        Self::with_cars(all, cars)
    }

    /// The players in `cars` (indices, by player) of `all`.
    pub fn with_cars<'a>(
        all: impl Into<CarsView<'a>>,
        cars: Vec<usize>,
    ) -> Result<Self, PlayersError> {
        let there = all.into().car_count();
        if cars.is_empty() || cars.len() > there {
            return Err(PlayersError::Count {
                players: cars.len(),
                cars: there,
            });
        }
        for (player, &car) in cars.iter().enumerate() {
            if car >= there {
                return Err(PlayersError::NoSuchCar(car));
            }
            if cars[..player].contains(&car) {
                return Err(PlayersError::SameCar(car));
            }
        }
        Ok(Self { cars })
    }

    /// By player, the index of the car.
    pub fn cars(&self) -> &[usize] {
        &self.cars
    }

    /// Runs one step on `track` with the input of each player.
    pub fn step(&self, track: &mut impl Track, inputs: &[PlayerInput]) {
        if inputs.first().is_some_and(|first| first.restart) {
            track.restart();
        }
        let mut by_car = [None; MAX_CARS];
        for (&car, input) in self.cars.iter().zip(inputs) {
            if let Some(slot) = by_car.get_mut(car) {
                *slot = Some(input.car);
            }
        }
        track.advance(by_car);
    }
}

/// The fixed input of `player` by tick, for headless runs: `scripted_input` for the first,
/// a drive of its own for the others, each half a second after the one before. Nobody does
/// anything in the first second.
pub fn scripted_player_input(player: usize, tick: u64) -> PlayerInput {
    let car = match player {
        0 => scripted_input(tick),
        _ => second_script(tick.saturating_sub(30 * (player as u64 - 1))),
    };
    PlayerInput {
        car,
        restart: false,
    }
}

fn second_script(tick: u64) -> CarInput {
    let none = CarInput::default();
    let throttle = CarInput {
        throttle: true,
        ..none
    };
    match tick {
        60..150 => throttle,
        150..330 => CarInput {
            reverse: true,
            left: true,
            ..none
        },
        330..600 => CarInput {
            right: true,
            ..throttle
        },
        600..660 => CarInput {
            left: true,
            handbrake: true,
            ..none
        },
        660..900 => throttle,
        _ => none,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::CarId;
    use crate::car::launch::{Direction, Launch};
    use crate::car_type::CarType;
    use engine::module::base::Pose;
    use glam::{Quat, Vec3};

    /// Two generated cars that drive at each other, and a third beside them.
    fn three_cars() -> CarSim {
        let mut sim = CarSim::new();
        let at = |x, z, rotation| Pose {
            position: Vec3::new(x, crate::car::CAR_REST_HEIGHT, z),
            rotation,
        };
        let half_turn = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
        let launch = Launch {
            speed_kmh: 40,
            direction: Direction::Forward,
            ..Launch::default()
        };
        let car = CarType::SEDAN;
        sim.load(
            [
                (car, 1, at(40.0, 0.0, half_turn), launch),
                (car, 2, at(20.0, 0.3, Quat::IDENTITY), launch),
                (car, 3, at(30.0, 12.0, Quat::IDENTITY), Launch::default()),
            ],
            0,
            [],
        );
        sim.launch_all();
        sim
    }

    fn run(sim: &mut CarSim, players: &Players, ticks: std::ops::Range<u64>) {
        for tick in ticks {
            let inputs: Vec<_> = (0..players.cars().len())
                .map(|player| scripted_player_input(player, tick))
                .collect();
            players.step(sim, &inputs);
        }
    }

    #[test]
    fn every_input_is_one_byte_and_back() {
        for byte in 0..64 {
            let input = PlayerInput::from_byte(byte).expect("all six bits mean something");
            assert_eq!(input.to_byte(), byte);
        }
        assert!((64..=u8::MAX).all(|byte| PlayerInput::from_byte(byte).is_none()));
        assert_eq!(PlayerInput::default().to_byte(), 0);
        let input = PlayerInput {
            car: CarInput {
                throttle: true,
                right: true,
                ..CarInput::default()
            },
            restart: true,
        };
        assert_eq!(input.to_byte(), 0b10_1001);
    }

    #[test]
    fn players_get_cars_that_exist_each_its_own() {
        let mut sim = three_cars();
        assert!(sim.set_driven(1));
        assert_eq!(Players::of(&sim, 1).expect("a car").cars(), [1]);
        assert_eq!(Players::of(&sim, 3).expect("cars").cars(), [1, 0, 2]);
        let count = |players| PlayersError::Count { players, cars: 3 };
        assert_eq!(Players::of(&sim, 4), Err(count(4)));
        assert_eq!(Players::of(&sim, 0), Err(count(0)));
        let with = |cars: &[usize]| Players::with_cars(&sim, cars.to_vec());
        assert_eq!(with(&[2, 0]).expect("cars").cars(), [2, 0]);
        assert_eq!(with(&[0, 3]), Err(PlayersError::NoSuchCar(3)));
        assert_eq!(with(&[0, 0]), Err(PlayersError::SameCar(0)));
        assert_eq!(with(&[0, 1, 2, 3]), Err(count(4)));
    }

    #[test]
    fn one_player_in_the_driven_car_is_the_scripted_run() {
        let (mut by_players, mut alone) = (three_cars(), three_cars());
        let players = Players::of(&by_players, 1).expect("a car");
        run(&mut by_players, &players, 0..150);
        for tick in 0..150 {
            alone.step(scripted_input(tick));
        }
        assert_eq!(by_players.state_hash(), alone.state_hash());
    }

    /// Each peer of a LAN game watches its own car.
    #[test]
    fn the_car_that_is_watched_has_no_part_in_the_run() {
        let (mut first, mut second) = (three_cars(), three_cars());
        let players = Players::of(&first, 2).expect("cars");
        assert!(second.set_driven(1));
        run(&mut first, &players, 0..200);
        run(&mut second, &players, 0..200);
        assert!(first.cars().take(2).all(|car| car.damage_version() > 0));
        assert_eq!(first.state_hash(), second.state_hash());
        // The input of the second player does have one.
        let mut one = three_cars();
        run(&mut one, &Players::of(&first, 1).expect("a car"), 0..200);
        assert_ne!(first.state_hash(), one.state_hash());
    }

    #[test]
    fn the_first_player_restarts_the_scene_for_all() {
        let restart = PlayerInput {
            restart: true,
            ..PlayerInput::default()
        };
        let none = PlayerInput::default();
        let mut sim = three_cars();
        let ids = |sim: &CarSim| sim.layout().cars.iter().map(|car| car.id).collect();
        let before: Vec<CarId> = ids(&sim);
        let players = Players::of(&sim, 2).expect("cars");
        run(&mut sim, &players, 0..200);
        assert!(sim.damage_version() > 0);
        // Nobody else may.
        players.step(&mut sim, &[none, restart]);
        assert!(sim.damage_version() > 0);
        players.step(&mut sim, &[restart, none]);
        assert_eq!((sim.damage_version(), sim.world().ticks()), (0, 1));
        assert_eq!(ids(&sim), before);
        // It goes on as a scene that has just started does.
        let mut fresh = three_cars();
        players.step(&mut fresh, &[none, none]);
        run(&mut sim, &players, 0..200);
        run(&mut fresh, &players, 0..200);
        assert_eq!(sim.state_hash(), fresh.state_hash());
    }

    #[test]
    fn nobody_drives_in_the_first_second() {
        for player in 0..MAX_CARS {
            assert!(
                (0..60).all(|tick| scripted_player_input(player, tick) == PlayerInput::default())
            );
            assert_ne!(scripted_player_input(player, 150), PlayerInput::default());
        }
    }
}
