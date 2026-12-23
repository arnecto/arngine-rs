//! A small game, written with nothing but the game API of the engine and what `cars::game`
//! gives. It runs without a window and does the same twice.

use std::path::Path;

use cars::game::{CarCommands, CarInput, CarQueries, CarSetup, Cars, PART_OFF};
use engine::{
    Error, Event, Game, ObjectId, Place, PlayerId, Pose, Program, Quat, Setup, Tick, Ui, Vec3,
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
    let mut game = Program::new("Wreck", Cars::new())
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
