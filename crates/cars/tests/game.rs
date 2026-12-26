//! A small game, written with nothing but the game API of the engine and what `cars::game`
//! gives. It runs without a window and does the same twice.

use std::path::Path;

use cars::game::{CarCommands, CarInput, CarQueries, CarSetup, Cars, PART_OFF};
use engine::{
    CharacterSpawn, Error, Event, Game, Headless, ObjectId, Place, PlayerId, Pose, Program, Quat,
    Setup, Tick, Ui, Vec3,
};

/// Drive through the gate and lose as many parts as you can.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wreck {
    player: Option<ObjectId>,
    gate: Option<ObjectId>,
    entered: u32,
    left: u32,
    parts_off: Vec<&'static str>,
    top_speed: f32,
}

impl Game for Wreck {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("one-wall")?;
        let beside = Pose {
            position: Vec3::new(0.0, 0.9, 12.0),
            rotation: Quat::IDENTITY,
        };
        cx.add_car("crossover", beside)?;
        Ok(())
    }

    fn start(&mut self, cx: &mut Tick) {
        *self = Self {
            player: cx.object("sedan 1"),
            gate: cx.zone("gate"),
            ..Self::default()
        };
        assert_eq!(cx.driven_car(), self.player);
        assert_eq!(cx.cars().len(), 2);
        if let Some(player) = self.player {
            cx.follow(player);
        }
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        match event {
            Event::ZoneEntered { zone, object } if Some(zone) == self.gate => {
                assert_eq!(Some(object), self.player);
                self.entered += 1;
            }
            Event::ZoneLeft { zone, .. } if Some(zone) == self.gate => self.left += 1,
            Event::Module(event) if event.name == PART_OFF => self.parts_off.push(event.part),
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        let Some(player) = self.player else {
            return;
        };
        let input = CarInput {
            throttle: cx.down(PlayerId::FIRST, "gas"),
            handbrake: cx.down(PlayerId::FIRST, "brake"),
            ..CarInput::default()
        };
        assert!(cx.drive(player, input));
        self.top_speed = self.top_speed.max(cx.car_speed(player).unwrap_or(0.0));
    }

    fn ui(&self, cx: &mut Ui) {
        cx.panel(Place::TopLeft, |panel| {
            panel.text(&format!("Parts off: {}", self.parts_off.len()));
        });
    }
}

fn played() -> (Wreck, u64) {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut game = Program::new("Wreck")
        .module(Cars::new())
        .assets(tests.join("../../assets"))
        .levels(tests.join("tests/levels"))
        .action("gas", &["W", "Up"])
        .action("brake", &["Space"])
        .headless(Wreck::default())
        .expect("it loads");
    assert!(game.hold(PlayerId::FIRST, "gas", true));
    game.steps(120);
    game.hold(PlayerId::FIRST, "gas", false);
    game.hold(PlayerId::FIRST, "brake", true);
    game.steps(60);
    (game.game().clone(), game.state_hash())
}

#[test]
fn a_game_counts_a_zone_entry_and_a_part_that_comes_off_the_same_twice() {
    let first = played();
    let (wreck, _) = &first;
    assert_eq!((wreck.entered, wreck.left), (1, 1), "{wreck:?}");
    assert!(!wreck.parts_off.is_empty(), "{wreck:?}");
    // Launched with 25 m/s, and the pedal was down.
    assert!(wreck.top_speed > 25.0, "{wreck:?}");
    assert_eq!(played(), first);
}

/// Drives the driven car while "gas" is held; "again" restarts the level and "next" goes on
/// to another one.
#[derive(Default)]
struct Tries {
    level: Option<&'static str>,
    starts: u32,
    parked: bool,
}

impl Game for Tries {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        if let Some(level) = self.level {
            cx.level(level)?;
        }
        if self.parked {
            let beside = Pose {
                position: Vec3::new(0.0, 0.9, 12.0),
                rotation: Quat::IDENTITY,
            };
            cx.add_car("crossover", beside)?;
        }
        Ok(())
    }

    fn start(&mut self, _cx: &mut Tick) {
        self.starts += 1;
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
        if cx.pressed(PlayerId::FIRST, "next") {
            cx.change_level("test-two-head-on").expect("it is there");
        }
        // Also in the step of a restart: the command must not reach the new try.
        if let Some(car) = cx.driven_car() {
            let input = CarInput {
                throttle: cx.down(PlayerId::FIRST, "gas"),
                ..CarInput::default()
            };
            cx.drive(car, input);
        }
    }
}

fn tries(level: Option<&'static str>, parked: bool) -> Headless<Tries> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let game = Tries {
        level,
        parked,
        ..Tries::default()
    };
    Program::new("Tries")
        .module(Cars::new())
        .assets(root.join("assets"))
        .levels(root.join("scenes"))
        .action("gas", &["W"])
        .action("again", &[])
        .action("next", &[])
        .headless(game)
        .expect("it loads")
}

/// The hashes of a try of two seconds with the pedal down.
fn a_try(game: &mut Headless<Tries>) -> Vec<u64> {
    game.hold(PlayerId::FIRST, "gas", true);
    (0..120)
        .map(|_| {
            game.steps(1);
            game.state_hash()
        })
        .collect()
}

fn press(game: &mut Headless<Tries>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

/// Each case: a level or the scene the cars begin with, with a car added in `load` or not.
#[test]
fn a_restart_runs_like_a_fresh_load() {
    for (level, parked) in [
        (Some("test-two-head-on"), false),
        (Some("test-two-sedans"), true),
        (None, true),
    ] {
        let fresh = a_try(&mut tries(level, parked));
        let mut game = tries(level, parked);
        a_try(&mut game);
        press(&mut game, "again");
        assert_eq!(game.game().starts, 2);
        assert_eq!(a_try(&mut game), fresh, "{level:?}");
    }
}

#[test]
fn a_change_of_level_runs_like_a_fresh_load_of_that_level() {
    let fresh = a_try(&mut tries(Some("test-two-head-on"), false));
    let mut game = tries(Some("test-thin-side"), true);
    a_try(&mut game);
    press(&mut game, "next");
    assert_eq!(game.game().starts, 2);
    assert_eq!(a_try(&mut game), fresh);
    // And it is the new level that a restart puts back.
    press(&mut game, "again");
    assert_eq!(a_try(&mut game), fresh);
}

/// Somebody stands in the way of a car.
#[derive(Default)]
struct InTheWay {
    me: Option<ObjectId>,
    touched: bool,
}

impl Game for InTheWay {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("one-wall")
    }

    fn start(&mut self, cx: &mut Tick) {
        let car = cx.driven_car().expect("a car");
        let pose = cx.pose(car).expect("it is there");
        let before = pose.position + pose.rotation * Vec3::X * 8.0;
        let at = Vec3::new(before.x, 0.0, before.z);
        self.me = cx.spawn_character(None, CharacterSpawn::at(at)).ok();
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        if let Event::ContactBegan { object, other } = event {
            let car = cx.driven_car();
            self.touched |=
                [Some(object), other].contains(&car) && [Some(object), other].contains(&self.me);
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        let me = self.me.expect("spawned");
        let feet = cx.pose(me).expect("it is there").position;
        assert!(feet.is_finite() && feet.y > -0.05, "{feet}");
    }
}

/// A character is as solid as a pillar to a car, and neither of the two breaks the world.
#[test]
fn a_car_hits_a_character_and_the_world_goes_on() {
    let run = || {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut game = Program::new("In the way")
            .module(Cars::new())
            .assets(tests.join("../../assets"))
            .levels(tests.join("tests/levels"))
            .headless(InTheWay::default())
            .expect("it loads");
        game.steps(240);
        assert!(game.game().touched);
        game.state_hash()
    };
    assert_eq!(run(), run());
}
